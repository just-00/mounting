use crate::daily::{
    daily_candidate_count, daily_candidate_pool_enough, resolve_city_codes,
    try_lock_after_poi_fetch,
};
use crate::models::{AmapStatus, DistrictRef, PoiRecord, ResolvedLocation};
use crate::regions::Regions;
use anyhow::Result;
use reqwest::Client;
use serde::de::Deserializer;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;
use tauri::{AppHandle, Emitter, Manager};

static PREFETCH_RUNNING: AtomicBool = AtomicBool::new(false);
static LAST_PREFETCH_ERROR: Mutex<Option<String>> = Mutex::new(None);
static CITY_FETCH_RUNNING: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));
static WANTED_POI_SCOPE: LazyLock<Mutex<Option<WantedPoiScope>>> =
    LazyLock::new(|| Mutex::new(None));
static POI_DEBUG: AtomicBool = AtomicBool::new(false);
static AMAP_REQ_SEQ: AtomicU64 = AtomicU64::new(1);
static DISTRICT_FLIGHT: FlightMap<Vec<DistrictRef>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static STREET_FLIGHT: FlightMap<Vec<DistrictRef>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static CENTER_FLIGHT: FlightMap<[f64; 2]> = LazyLock::new(|| Mutex::new(HashMap::new()));
static REGEO_FLIGHT: FlightMap<String> = LazyLock::new(|| Mutex::new(HashMap::new()));
static AMAP_PROBE_FLIGHT: FlightMap<AmapStatus> = LazyLock::new(|| Mutex::new(HashMap::new()));
static REGEO_CACHE: LazyLock<Mutex<RegeoCache>> = LazyLock::new(|| {
    Mutex::new(RegeoCache {
        entries: HashMap::new(),
        order: VecDeque::new(),
    })
});

type FlightSlot<T> = Arc<tokio::sync::Mutex<Option<Result<T, String>>>>;
type FlightMap<T> = LazyLock<Mutex<HashMap<String, FlightSlot<T>>>>;

const REGEO_CACHE_LIMIT: usize = 64;

struct RegeoCache {
    entries: HashMap<String, ResolvedLocation>,
    order: VecDeque<String>,
}

#[derive(Debug, Clone)]
struct WantedPoiScope {
    city_code: String,
    district_code: Option<String>,
}

fn normalize_district_code(district_code: Option<&str>) -> Option<String> {
    district_code
        .map(str::trim)
        .filter(|code| !code.is_empty())
        .map(ToString::to_string)
}

fn set_wanted_poi_scope(city_code: &str, district_code: Option<&str>) {
    *WANTED_POI_SCOPE.lock().unwrap() = Some(WantedPoiScope {
        city_code: city_code.to_string(),
        district_code: normalize_district_code(district_code),
    });
}

fn narrow_wanted_poi_district(city_code: &str, district_code: &str) {
    let mut guard = WANTED_POI_SCOPE.lock().unwrap();
    match guard.as_mut() {
        Some(wanted) if wanted.city_code == city_code => {
            wanted.district_code = Some(district_code.to_string());
        }
        _ => {
            *guard = Some(WantedPoiScope {
                city_code: city_code.to_string(),
                district_code: Some(district_code.to_string()),
            });
        }
    }
}

fn wanted_poi_scope() -> Option<WantedPoiScope> {
    WANTED_POI_SCOPE.lock().unwrap().clone()
}

fn poi_fetch_superseded(city_code: &str) -> bool {
    matches!(
        wanted_poi_scope().as_ref(),
        Some(wanted) if wanted.city_code != city_code
    )
}

fn poi_district_unwanted(city_code: &str, district_code: &str) -> bool {
    district_is_unwanted(wanted_poi_scope().as_ref(), city_code, district_code)
}

fn district_is_unwanted(
    wanted: Option<&WantedPoiScope>,
    city_code: &str,
    district_code: &str,
) -> bool {
    match wanted {
        Some(scope) if scope.city_code == city_code => match scope.district_code.as_deref() {
            Some(wanted_district) if wanted_district != district_code => true,
            _ => false,
        },
        _ => false,
    }
}

pub fn configure_from_cli_args() {
    let debug = std::env::args().any(|arg| arg == "--debug");
    POI_DEBUG.store(debug, Ordering::SeqCst);
    if debug {
        eprintln!("[poi] debug mode enabled");
    }
}

fn poi_debug_enabled() -> bool {
    POI_DEBUG.load(Ordering::SeqCst)
}

fn log_poi(kind: &str, message: &str) {
    eprintln!("[poi] {kind:<8} {message}");
}

fn regeo_cache_key(longitude: f64, latitude: f64) -> String {
    format!("{longitude:.4},{latitude:.4}")
}

fn regeo_cache_get(key: &str) -> Option<ResolvedLocation> {
    REGEO_CACHE.lock().unwrap().entries.get(key).cloned()
}

fn regeo_cache_put(key: String, value: ResolvedLocation) {
    let mut cache = REGEO_CACHE.lock().unwrap();
    if cache.entries.contains_key(&key) {
        cache.entries.insert(key, value);
        return;
    }
    while cache.order.len() >= REGEO_CACHE_LIMIT {
        if let Some(old) = cache.order.pop_front() {
            cache.entries.remove(&old);
        }
    }
    cache.order.push_back(key.clone());
    cache.entries.insert(key, value);
}

async fn singleflight<T, F, Fut>(
    slots: &Mutex<HashMap<String, FlightSlot<T>>>,
    key: String,
    label: &str,
    fetch: F,
) -> Result<T>
where
    T: Clone,
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<T>>,
{
    let slot = {
        let mut map = slots.lock().unwrap();
        map.entry(key.clone())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(None)))
            .clone()
    };
    let mut guard = slot.lock().await;
    if let Some(existing) = guard.as_ref() {
        log_poi("wait", &format!("api {label} (same request in-flight)"));
        return match existing {
            Ok(value) => Ok(value.clone()),
            Err(err) => anyhow::bail!("{err}"),
        };
    }
    let result = fetch().await;
    *guard = Some(match &result {
        Ok(value) => Ok(value.clone()),
        Err(err) => Err(err.to_string()),
    });
    drop(guard);
    slots.lock().unwrap().remove(&key);
    result
}

async fn amap_get_text(client: &Client, url: &str, label: &str) -> Result<String> {
    let id = AMAP_REQ_SEQ.fetch_add(1, Ordering::Relaxed);
    let started = Instant::now();
    log_poi("network", &format!("api #{id} {label}"));
    let resp = match client.get(url).send().await {
        Ok(resp) => resp,
        Err(err) if err.is_timeout() => {
            log_poi(
                "network",
                &format!(
                    "api #{id} timeout {label} {}ms",
                    started.elapsed().as_millis()
                ),
            );
            anyhow::bail!("高德请求失败: 请求超时");
        }
        Err(err) => {
            log_poi(
                "network",
                &format!(
                    "api #{id} network-error {label} {}ms err={err}",
                    started.elapsed().as_millis()
                ),
            );
            anyhow::bail!("高德请求失败: 网络错误（{err}）");
        }
    };
    let status = resp.status();
    let body = resp.text().await.map_err(|err| {
        log_poi(
            "network",
            &format!(
                "api #{id} read-error {label} {}ms err={err}",
                started.elapsed().as_millis()
            ),
        );
        anyhow::anyhow!("高德请求失败: 网络读取失败（{err}）")
    })?;
    log_poi(
        "network",
        &format!(
            "api #{id} done http={status} bytes={} {}ms",
            body.len(),
            started.elapsed().as_millis()
        ),
    );
    Ok(body)
}

pub async fn load_city_districts(
    storage_root: &Path,
    amap_key: &str,
    city_code: &str,
) -> Result<Vec<DistrictRef>> {
    if let Some(list) = read_city_districts_cache(storage_root, city_code) {
        log_poi(
            "cached",
            &format!("api districts city={city_code} count={}", list.len()),
        );
        return Ok(list);
    }
    if amap_key.trim().is_empty() {
        log_poi(
            "skip",
            &format!("api districts city={city_code} (no amap key)"),
        );
        return Ok(Vec::new());
    }
    log_poi("network", &format!("api districts city={city_code}"));
    let key = city_code.to_string();
    let amap_key = amap_key.to_string();
    let root = storage_root.to_path_buf();
    let label = format!("districts city={key}");
    singleflight(&DISTRICT_FLIGHT, key.clone(), &label, || async move {
        let list = fetch_city_districts(&amap_key, &key).await?;
        write_city_districts_cache(&root, &key, &list)?;
        Ok(list)
    })
    .await
}

pub async fn load_district_streets(
    storage_root: &Path,
    amap_key: &str,
    district_code: &str,
) -> Result<Vec<DistrictRef>> {
    load_district_streets_logged(storage_root, amap_key, district_code, true).await
}

async fn load_district_streets_logged(
    storage_root: &Path,
    amap_key: &str,
    district_code: &str,
    log_cached: bool,
) -> Result<Vec<DistrictRef>> {
    if let Some(list) = read_district_streets_cache(storage_root, district_code) {
        if log_cached {
            log_poi(
                "cached",
                &format!("api streets district={district_code} count={}", list.len()),
            );
        }
        return Ok(list);
    }
    if amap_key.trim().is_empty() {
        log_poi(
            "skip",
            &format!("api streets district={district_code} (no amap key)"),
        );
        return Ok(Vec::new());
    }
    log_poi("network", &format!("api streets district={district_code}"));
    let key = district_code.to_string();
    let amap_key = amap_key.to_string();
    let root = storage_root.to_path_buf();
    let label = format!("streets district={key}");
    singleflight(&STREET_FLIGHT, key.clone(), &label, || async move {
        let list = fetch_district_streets(&amap_key, &key).await?;
        write_district_streets_cache(&root, &key, &list)?;
        Ok(list)
    })
    .await
}

pub async fn load_city_center(
    storage_root: &Path,
    amap_key: &str,
    city_code: &str,
    from_pois: Option<[f64; 2]>,
) -> Result<[f64; 2]> {
    if let Some(center) = read_city_center_cache(storage_root, city_code) {
        log_poi("cached", &format!("api center city={city_code}"));
        return Ok(center);
    }
    if let Some(center) = from_pois {
        log_poi(
            "cached",
            &format!("api center city={city_code} (from db spots)"),
        );
        write_city_center_cache(storage_root, city_code, center)?;
        return Ok(center);
    }
    if amap_key.trim().is_empty() {
        anyhow::bail!("高德 API Key 未配置");
    }
    log_poi("network", &format!("api center city={city_code}"));
    let key = city_code.to_string();
    let amap_key = amap_key.to_string();
    let root = storage_root.to_path_buf();
    let label = format!("center city={key}");
    singleflight(&CENTER_FLIGHT, key.clone(), &label, || async move {
        let (lng, lat) = fetch_city_center(&amap_key, &key).await?;
        let center = [lng, lat];
        write_city_center_cache(&root, &key, center)?;
        Ok(center)
    })
    .await
}

const MAX_CONCURRENT_POI_REQUESTS: usize = 1;
const MAX_PAGES_PER_KEYWORD: u32 = 3;
const AROUND_RADIUS_METERS: u32 = 15_000;
const AMAP_QPS_RETRY_ATTEMPTS: u32 = 5;
const AMAP_PROBE_TIMEOUT_SECS: u64 = 5;
const AMAP_PROBE_QPS_ATTEMPTS: u32 = 2;
pub const AMAP_STATUS_EVENT: &str = "amap-status";
const KEYWORD_INCOMPLETE_RETRIES: u32 = 3;
const KEYWORD_RETRY_DELAYS_MS: [u64; 3] = [2_000, 4_000, 8_000];
const CITY_SWEEP_RETRY_DELAY_MS: u64 = 5_000;
const DEBUG_CACHE_CHECK_EVERY: usize = 20;

const POI_KEYWORDS: &[&str] = &[
    "风景名胜",
    "公园",
    "森林公园",
    "自然保护区",
    "地质公园",
    "山峰",
    "湿地",
    "湖泊",
    "自然风景",
];

struct PageFetchResult {
    page: u32,
    pois: Vec<AmapPoi>,
    elapsed_ms: u128,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct PoiFetchDoneKey {
    district: String,
    street: String,
    keyword: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CityPoiProgress {
    #[serde(default)]
    done: Vec<PoiFetchDoneKey>,
}

impl CityPoiProgress {
    fn is_done(&self, district: &str, street: &str, keyword: &str) -> bool {
        self.done.iter().any(|item| {
            item.district == district && item.street == street && item.keyword == keyword
        })
    }

    fn mark_done(&mut self, district: &str, street: &str, keyword: &str) {
        if self.is_done(district, street, keyword) {
            return;
        }
        self.done.push(PoiFetchDoneKey {
            district: district.to_string(),
            street: street.to_string(),
            keyword: keyword.to_string(),
        });
    }

    fn clear_district(&mut self, district: &str) {
        self.done.retain(|item| item.district != district);
    }
}

fn street_search_keyword(street_name: &str, keyword: &str) -> String {
    let street = street_name.trim();
    if street.is_empty() {
        keyword.to_string()
    } else {
        format!("{street} {keyword}")
    }
}

fn amap_types_for_keyword(keyword: &str) -> Option<&'static str> {
    match keyword {
        "风景名胜" | "自然保护区" | "地质公园" | "湿地" | "自然风景" => {
            Some("110000")
        }
        "公园" => Some("110100|110101|110103|110105"),
        "森林公园" => Some("110101"),
        "山峰" => Some("190401"),
        "湖泊" => Some("190405"),
        _ => None,
    }
}

fn search_query_for_keyword(street_name: &str, keyword: &str) -> (String, Option<&'static str>) {
    let types = amap_types_for_keyword(keyword);
    if types.is_some() {
        (keyword.to_string(), types)
    } else {
        (street_search_keyword(street_name, keyword), types)
    }
}

fn street_search_units(district: &DistrictRef, streets: &[DistrictRef]) -> Vec<DistrictRef> {
    if streets.is_empty() {
        vec![district.clone()]
    } else {
        streets.to_vec()
    }
}

fn should_debug_abort(
    debug: bool,
    ingest_count: usize,
    poi_already_cached: bool,
    keyword_done: bool,
) -> bool {
    debug
        && ingest_count > 0
        && ingest_count % DEBUG_CACHE_CHECK_EVERY == 0
        && poi_already_cached
        && keyword_done
}

fn debug_abort_message(poi: &PoiRecord, district: &str, street: &str, keyword: &str) -> String {
    format!(
        "cached POI pulled again after street keyword already done poi_id={} name={} city={} district={} street={} keyword={}",
        poi.poi_id, poi.name, poi.city_code, district, street, keyword
    )
}

fn ingest_amap_pois<F>(
    pois: Vec<AmapPoi>,
    page: u32,
    city_code: &str,
    city_name: &str,
    province_name: &str,
    search_adcode: &str,
    district_name: &str,
    street_name: &str,
    keyword: &str,
    seen_ids: &mut HashSet<String>,
    collected: &mut Vec<PoiRecord>,
    on_batch: &mut F,
) -> Result<bool>
where
    F: FnMut(&[PoiRecord]) -> Result<()>,
{
    let empty_page = pois.is_empty();
    let mut batch = Vec::new();
    for p in pois {
        if !amap_poi_in_search_area(&p, search_adcode, district_name, city_code, city_name) {
            if poi_debug_enabled() {
                eprintln!(
                    "[poi] skip out-of-area city={city_code} search={search_adcode} street={street_name} keyword={keyword} page={page} id={} name={} adcode={} cityname={}",
                    p.id, p.name, p.adcode, p.cityname
                );
            }
            continue;
        }
        let poi = map_amap_poi(&p, city_code, city_name, province_name);
        if poi.latitude == 0.0 && poi.longitude == 0.0 {
            continue;
        }
        if is_secondary_poi_name(&poi.name) {
            if poi_debug_enabled() {
                eprintln!(
                    "[poi] skip sub-poi city={city_code} search={search_adcode} street={street_name} keyword={keyword} page={page} id={} name={}",
                    poi.poi_id, poi.name
                );
            }
            continue;
        }
        if is_non_nature_poi(&poi) {
            if poi_debug_enabled() {
                eprintln!(
                    "[poi] skip non-nature city={city_code} search={search_adcode} street={street_name} keyword={keyword} page={page} id={} name={} types={}",
                    poi.poi_id, poi.name, poi.types
                );
            }
            continue;
        }
        if seen_ids.insert(poi.poi_id.clone()) {
            if poi_debug_enabled() {
                eprintln!(
                    "[poi] poi ready city={city_code} search={search_adcode} street={street_name} keyword={keyword} page={page} id={} name={}",
                    poi.poi_id, poi.name
                );
            }
            collected.push(poi.clone());
            batch.push(poi);
        } else if !poi.cover_url.is_empty() {
            if let Some(existing) = collected.iter_mut().find(|item| item.poi_id == poi.poi_id) {
                let merged = merge_cover_url(&existing.cover_url, &poi.cover_url);
                if merged != existing.cover_url {
                    existing.cover_url = merged;
                    batch.push(existing.clone());
                }
            }
        }
    }
    if !batch.is_empty() {
        on_batch(&batch)?;
    }
    Ok(empty_page)
}

fn valid_search_center(center: [f64; 2]) -> Option<[f64; 2]> {
    if center[0] == 0.0 && center[1] == 0.0 {
        None
    } else {
        Some(center)
    }
}

async fn fetch_pois_for_keyword<F, A>(
    amap_key: &str,
    city_code: &str,
    city_name: &str,
    province_name: &str,
    search_adcode: &str,
    district_name: &str,
    street_name: &str,
    keyword: &str,
    search_center: Option<[f64; 2]>,
    mut should_abort: A,
    mut on_batch: F,
) -> Result<(Vec<PoiRecord>, bool)>
where
    F: FnMut(&[PoiRecord]) -> Result<()>,
    A: FnMut() -> bool,
{
    if amap_key.is_empty() {
        anyhow::bail!("高德 API Key 未配置");
    }

    let (query, types) = search_query_for_keyword(street_name, keyword);
    if poi_debug_enabled() {
        let area_label = if street_name.is_empty() {
            if district_name.is_empty() {
                city_name.to_string()
            } else {
                format!("{city_name}/{district_name}")
            }
        } else if district_name.is_empty() {
            format!("{city_name}/{street_name}")
        } else {
            format!("{city_name}/{district_name}/{street_name}")
        };
        eprintln!(
            "[poi] fetch start city={city_code} search={search_adcode} ({province_name}/{area_label}) keyword={keyword} query={query} concurrency={MAX_CONCURRENT_POI_REQUESTS}"
        );
    }

    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()?;
    let mut collected = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut complete = true;

    for page in 1..=MAX_PAGES_PER_KEYWORD {
        if should_abort() {
            eprintln!(
                "[poi] abort fetch city={city_code} search={search_adcode} street={street_name} keyword={keyword}"
            );
            complete = false;
            break;
        }

        let PageFetchResult {
            page,
            pois,
            elapsed_ms,
        } = match fetch_amap_page(&client, amap_key, search_adcode, &query, types, page).await {
            Ok(result) => result,
            Err(err) => {
                let message = err.to_string();
                eprintln!(
                    "[poi] skip failed request city={city_code} search={search_adcode} street={street_name} keyword={keyword} page={page}: {err:#}"
                );
                if is_unrecoverable_amap_error(&message) {
                    return Err(err);
                }
                complete = false;
                break;
            }
        };

        if poi_debug_enabled() {
            eprintln!(
                "[poi] response city={city_code} search={search_adcode} street={street_name} keyword={keyword} page={page} count={} ({elapsed_ms}ms)",
                pois.len()
            );
        }

        let empty_page = ingest_amap_pois(
            pois,
            page,
            city_code,
            city_name,
            province_name,
            search_adcode,
            district_name,
            street_name,
            keyword,
            &mut seen_ids,
            &mut collected,
            &mut on_batch,
        )?;
        if should_abort() {
            complete = false;
            break;
        }
        if empty_page {
            break;
        }
    }

    let around_center = if keyword == "公园" {
        search_center.and_then(valid_search_center)
    } else {
        None
    };
    if complete {
        if let Some(center) = around_center {
            for page in 1..=MAX_PAGES_PER_KEYWORD {
                if should_abort() {
                    complete = false;
                    break;
                }
                let PageFetchResult {
                    page,
                    pois,
                    elapsed_ms,
                } = match fetch_amap_around(&client, amap_key, center, &query, types, page).await {
                    Ok(result) => result,
                    Err(err) => {
                        let message = err.to_string();
                        eprintln!(
                            "[poi] skip failed around city={city_code} search={search_adcode} street={street_name} keyword={keyword} page={page}: {err:#}"
                        );
                        if is_unrecoverable_amap_error(&message) {
                            return Err(err);
                        }
                        complete = false;
                        break;
                    }
                };
                if poi_debug_enabled() {
                    eprintln!(
                        "[poi] around city={city_code} search={search_adcode} street={street_name} keyword={keyword} page={page} count={} ({elapsed_ms}ms)",
                        pois.len()
                    );
                }
                let empty_page = ingest_amap_pois(
                    pois,
                    page,
                    city_code,
                    city_name,
                    province_name,
                    search_adcode,
                    district_name,
                    street_name,
                    keyword,
                    &mut seen_ids,
                    &mut collected,
                    &mut on_batch,
                )?;
                if should_abort() {
                    complete = false;
                    break;
                }
                if empty_page {
                    break;
                }
            }
        }
    }

    Ok((collected, complete))
}

fn is_amap_qps_limit(info: &str) -> bool {
    info.contains("CUQPS_HAS_EXCEEDED_THE_LIMIT") || info.contains("CQPS_HAS_EXCEEDED_THE_LIMIT")
}

async fn fetch_amap_page(
    client: &Client,
    amap_key: &str,
    search_adcode: &str,
    keyword: &str,
    types: Option<&str>,
    page: u32,
) -> Result<PageFetchResult> {
    let types_q = types
        .map(|value| format!("&types={}", urlencoding::encode(value)))
        .unwrap_or_default();
    let url = format!(
        "https://restapi.amap.com/v3/place/text?key={}&keywords={}&city={}&citylimit=true&offset=25&page={}{}&extensions=all",
        amap_key,
        urlencoding::encode(keyword),
        search_adcode,
        page,
        types_q
    );
    let mut delay_ms = 400u64;
    let mut last_err = None;
    for attempt in 1..=AMAP_QPS_RETRY_ATTEMPTS {
        let started = Instant::now();
        let label =
            format!("place search={search_adcode} keyword={keyword} page={page} attempt={attempt}");
        let body = amap_get_text(client, &url, &label).await?;
        let elapsed_ms = started.elapsed().as_millis();
        let resp: AmapPlaceResponse = serde_json::from_str(&body).map_err(|err| {
            eprintln!(
                "[poi] parse error search={search_adcode} keyword={keyword} page={page}: {err} ({elapsed_ms}ms)"
            );
            anyhow::anyhow!("高德 POI 请求失败: 响应无法解析（{err}）")
        })?;
        if resp.status == "1" {
            return Ok(PageFetchResult {
                page,
                pois: resp.pois.unwrap_or_default(),
                elapsed_ms,
            });
        }
        let info = resp.info.unwrap_or_else(|| "unknown".into());
        eprintln!(
            "[poi] api error search={search_adcode} keyword={keyword} info={info} ({elapsed_ms}ms)"
        );
        if is_amap_qps_limit(&info) && attempt < AMAP_QPS_RETRY_ATTEMPTS {
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
            delay_ms = (delay_ms * 2).min(8_000);
            continue;
        }
        last_err = Some(info);
        break;
    }
    anyhow::bail!(
        "{}",
        describe_amap_error(
            "高德 POI 请求",
            &last_err.unwrap_or_else(|| "unknown".into())
        )
    )
}

async fn fetch_amap_around(
    client: &Client,
    amap_key: &str,
    location: [f64; 2],
    keyword: &str,
    types: Option<&str>,
    page: u32,
) -> Result<PageFetchResult> {
    let types_q = types
        .map(|value| format!("&types={}", urlencoding::encode(value)))
        .unwrap_or_default();
    let keywords_q = if keyword.trim().is_empty() {
        String::new()
    } else {
        format!("&keywords={}", urlencoding::encode(keyword))
    };
    let url = format!(
        "https://restapi.amap.com/v3/place/around?key={}&location={},{}{}{}&radius={}&offset=25&page={}&extensions=all",
        amap_key,
        location[0],
        location[1],
        keywords_q,
        types_q,
        AROUND_RADIUS_METERS,
        page
    );
    let mut delay_ms = 400u64;
    let mut last_err = None;
    for attempt in 1..=AMAP_QPS_RETRY_ATTEMPTS {
        let started = Instant::now();
        let label = format!(
            "around loc={},{} keyword={keyword} page={page} attempt={attempt}",
            location[0], location[1]
        );
        let body = amap_get_text(client, &url, &label).await?;
        let elapsed_ms = started.elapsed().as_millis();
        let resp: AmapPlaceResponse = serde_json::from_str(&body).map_err(|err| {
            eprintln!(
                "[poi] parse error around loc={},{} keyword={keyword} page={page}: {err} ({elapsed_ms}ms)",
                location[0], location[1]
            );
            anyhow::anyhow!("高德 POI 请求失败: 响应无法解析（{err}）")
        })?;
        if resp.status == "1" {
            return Ok(PageFetchResult {
                page,
                pois: resp.pois.unwrap_or_default(),
                elapsed_ms,
            });
        }
        let info = resp.info.unwrap_or_else(|| "unknown".into());
        eprintln!(
            "[poi] api error around loc={},{} keyword={keyword} info={info} ({elapsed_ms}ms)",
            location[0], location[1]
        );
        if is_amap_qps_limit(&info) && attempt < AMAP_QPS_RETRY_ATTEMPTS {
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
            delay_ms = (delay_ms * 2).min(8_000);
            continue;
        }
        last_err = Some(info);
        break;
    }
    anyhow::bail!(
        "{}",
        describe_amap_error(
            "高德周边 POI 请求",
            &last_err.unwrap_or_else(|| "unknown".into())
        )
    )
}

fn daily_prefetch_has_enough(app: &AppHandle) -> bool {
    let state = app.state::<crate::state::AppState>();
    let Ok(recommendation) = state.with_config(|c| c.recommendation.clone()) else {
        return false;
    };
    match state.with_db(|db| daily_candidate_count(db, &state.regions, &recommendation)) {
        Ok(count) => daily_candidate_pool_enough(count),
        Err(_) => false,
    }
}

fn should_abort_city_fetch(
    city_code: &str,
    cancellable: bool,
    stop_when_daily_enough: bool,
    app: &AppHandle,
) -> bool {
    (cancellable && poi_fetch_superseded(city_code))
        || (stop_when_daily_enough && daily_prefetch_has_enough(app))
}

fn finish_daily_prefetch_if_enough(app: &AppHandle, stop_when_daily_enough: bool) -> bool {
    if !stop_when_daily_enough || !daily_prefetch_has_enough(app) {
        return false;
    }
    log_poi("skip", "daily pool has more than 10 spots, stop prefetch");
    let state = app.state::<crate::state::AppState>();
    if let Ok(recommendation) = state.with_config(|c| c.recommendation.clone()) {
        let _ = state.with_db(|db| try_lock_after_poi_fetch(db, &state.regions, &recommendation));
    }
    true
}

fn emit_city_progress(app: &AppHandle, city_code: &str, batch_count: usize, city_total: usize) {
    let payload = serde_json::json!({
        "cityCode": city_code,
        "count": batch_count,
        "total": city_total,
    });
    let _ = app.emit("poi-city-progress", payload.clone());
    let _ = app.emit("poi-prefetch-progress", payload);
}

pub fn spawn_city_poi_fetch(app: AppHandle, city_code: String, rebuild: bool) -> bool {
    spawn_city_poi_fetch_with(app, city_code, rebuild, false, false, None)
}

pub fn spawn_city_poi_fetch_with(
    app: AppHandle,
    city_code: String,
    rebuild: bool,
    cancellable: bool,
    stop_when_daily_enough: bool,
    district_code: Option<String>,
) -> bool {
    let focus = normalize_district_code(district_code.as_deref());
    {
        let mut running = CITY_FETCH_RUNNING.lock().unwrap();
        if running.contains(&city_code) {
            if let Some(district) = focus.as_deref() {
                narrow_wanted_poi_district(&city_code, district);
                log_poi(
                    "skip",
                    &format!("city {city_code} fetch=already-running focus={district}"),
                );
            } else {
                log_poi("skip", &format!("city {city_code} fetch=already-running"));
            }
            return false;
        }
        running.insert(city_code.clone());
    }

    log_poi(
        "start",
        &format!(
            "city {city_code} spawn rebuild={rebuild} cancellable={cancellable} district={}",
            focus.as_deref().unwrap_or("all")
        ),
    );
    set_wanted_poi_scope(&city_code, focus.as_deref());
    tauri::async_runtime::spawn(async move {
        let result: Result<usize> = async {
            let state = app.state::<crate::state::AppState>();
            let root = state.storage_root()?;
            let amap_key = state.effective_amap_key();
            if amap_key.is_empty() {
                anyhow::bail!("高德 API Key 未配置，请在设置中填写");
            }
            if finish_daily_prefetch_if_enough(&app, stop_when_daily_enough) {
                return Ok(0);
            }

            let (province_name, city_name) = state
                .regions
                .find_city(&city_code)
                .ok_or_else(|| anyhow::anyhow!("unknown city code {}", city_code))?;

            let districts = load_city_districts(&root, &amap_key, &city_code).await?;

            let units = poi_search_units(&city_code, &districts);

            if rebuild {
                if let Some(district) = focus.as_deref() {
                    state.with_db(|db| db.delete_poi_by_district(district))?;
                    let _ = delete_district_pois_cache(&root, district);
                    let mut progress = read_city_poi_progress(&root, &city_code).unwrap_or_default();
                    progress.clear_district(district);
                    write_city_poi_progress(&root, &city_code, &progress)?;
                    let _ = delete_city_poi_format(&root, &city_code);
                } else {
                    state.with_db(|db| db.delete_poi_by_city(&city_code))?;
                    for unit in &units {
                        let _ = delete_district_pois_cache(&root, &unit.code);
                    }
                    let _ = delete_city_poi_progress(&root, &city_code);
                    let _ = delete_city_poi_format(&root, &city_code);
                    let _ = delete_legacy_city_poi_backup(&root, &city_code);
                }
            }

            let mut progress = if rebuild {
                CityPoiProgress::default()
            } else {
                read_city_poi_progress(&root, &city_code).unwrap_or_default()
            };
            let cached_spots = state
                .with_db(|db| db.get_pois_by_city(&city_code))
                .map(|pois| pois.len())
                .unwrap_or(0);
            let fetch_mode = if rebuild {
                "rebuild"
            } else if city_poi_caches_complete(&root, &city_code) {
                "skip-complete"
            } else if progress.done.is_empty() {
                "fresh"
            } else {
                "resume"
            };
            log_poi(
                if fetch_mode == "fresh" || fetch_mode == "rebuild" {
                    "network"
                } else if fetch_mode == "skip-complete" {
                    "cached"
                } else {
                    "resume"
                },
                &format!(
                    "city {city_code} {city_name} spots={cached_spots}({}) fetch={fetch_mode} done_keywords={} districts={}",
                    if cached_spots > 0 { "cached/db" } else { "empty" },
                    progress.done.len(),
                    units.len()
                ),
            );

            let fetched_at = chrono::Local::now().to_rfc3339();
            let mut city_total = 0usize;
            let mut ingest_count = 0usize;
            let city_code_ref = city_code.as_str();
            let mut collected: Vec<PoiRecord> = Vec::new();
            let mut seen_ids = HashSet::new();
            let debug = poi_debug_enabled();
            let resume = fetch_mode == "resume";
            let mut city_pass = 0u32;
            let mut all_units_finished;

            loop {
                city_pass += 1;
                all_units_finished = true;
                let mut incomplete_keywords = 0usize;

                for district in &units {
                    if should_abort_city_fetch(
                        &city_code,
                        cancellable,
                        stop_when_daily_enough,
                        &app,
                    ) {
                        eprintln!("[poi] abort remaining districts city={city_code}");
                        all_units_finished = false;
                        break;
                    }
                    if poi_district_unwanted(&city_code, &district.code) {
                        log_poi(
                            "skip",
                            &format!(
                                "district {city_name}/{} (not current explore place)",
                                district.name
                            ),
                        );
                        continue;
                    }

                    let streets =
                        load_district_streets_logged(&root, &amap_key, &district.code, false).await?;
                    let street_units = street_search_units(district, &streets);
                    let search_adcode = search_adcode_for_unit(&city_code, district);
                    if all_street_keywords_done(&progress, district, &street_units) {
                        log_poi(
                            "cached",
                            &format!(
                                "district {city_name}/{} streets={} keywords={} (already fetched)",
                                district.name,
                                street_units.len(),
                                street_units.len() * POI_KEYWORDS.len()
                            ),
                        );
                        continue;
                    }
                    log_poi(
                        keyword_log_kind(resume, city_pass, 0),
                        &format!(
                            "district {city_name}/{} streets={}",
                            district.name,
                            street_units.len()
                        ),
                    );

                    let mut district_part: Vec<PoiRecord> = Vec::new();
                    let mut district_ids = HashSet::new();
                    let mut cached_street_names: Vec<String> = Vec::new();

                    'streets: for street in &street_units {
                        if should_abort_city_fetch(
                            &city_code,
                            cancellable,
                            stop_when_daily_enough,
                            &app,
                        ) || poi_district_unwanted(&city_code, &district.code)
                        {
                            eprintln!("[poi] abort remaining streets city={city_code}");
                            all_units_finished = false;
                            break 'streets;
                        }
                        let remaining_keywords =
                            pending_keywords(&progress, &district.code, &street.name);
                        let cached_keywords = POI_KEYWORDS.len() - remaining_keywords.len();
                        if remaining_keywords.is_empty() {
                            cached_street_names.push(street.name.clone());
                            continue;
                        }
                        if !cached_street_names.is_empty() {
                            log_poi(
                                "cached",
                                &format!(
                                    "street {city_name}/{} skip={} {}",
                                    district.name,
                                    cached_street_names.len(),
                                    cached_street_names.join(",")
                                ),
                            );
                            cached_street_names.clear();
                        }
                        if cached_keywords > 0 {
                            let skipped_done: Vec<&str> = POI_KEYWORDS
                                .iter()
                                .copied()
                                .filter(|keyword| {
                                    progress.is_done(&district.code, &street.name, keyword)
                                })
                                .collect();
                            log_poi(
                                "cached",
                                &format!(
                                    "keyword {city_name}/{}/{} skip={}",
                                    district.name,
                                    street.name,
                                    skipped_done.join(",")
                                ),
                            );
                            log_poi(
                                "retry",
                                &format!(
                                    "keyword {city_name}/{}/{} remaining={}",
                                    district.name,
                                    street.name,
                                    remaining_keywords.join(",")
                                ),
                            );
                        }
                        for keyword in POI_KEYWORDS {
                            if progress.is_done(&district.code, &street.name, keyword) {
                                continue;
                            }
                            if should_abort_city_fetch(
                                &city_code,
                                cancellable,
                                stop_when_daily_enough,
                                &app,
                            ) || poi_district_unwanted(&city_code, &district.code)
                            {
                                all_units_finished = false;
                                break 'streets;
                            }

                            let keyword_done = false;
                            let district_code = district.code.clone();
                            let street_name = street.name.clone();
                            let keyword_owned = (*keyword).to_string();
                            let mut part = Vec::new();
                            let mut complete = false;
                            for attempt in 0..=KEYWORD_INCOMPLETE_RETRIES {
                                if should_abort_city_fetch(
                                    &city_code,
                                    cancellable,
                                    stop_when_daily_enough,
                                    &app,
                                ) || poi_district_unwanted(&city_code, &district.code)
                                {
                                    all_units_finished = false;
                                    break 'streets;
                                }
                                let log_kind = keyword_log_kind(resume, city_pass, attempt);
                                if log_kind == "retry" {
                                    log_poi(
                                        "retry",
                                        &format!(
                                            "keyword {city_name}/{}/{} {keyword} pass={city_pass} attempt={}",
                                            district.name,
                                            street.name,
                                            attempt + 1
                                        ),
                                    );
                                }
                                if attempt > 0 {
                                    let delay_index = (attempt as usize - 1)
                                        .min(KEYWORD_RETRY_DELAYS_MS.len() - 1);
                                    tokio::time::sleep(std::time::Duration::from_millis(
                                        KEYWORD_RETRY_DELAYS_MS[delay_index],
                                    ))
                                    .await;
                                }
                                let (fetched, done) = fetch_pois_for_keyword(
                                    &amap_key,
                                    city_code_ref,
                                    &city_name,
                                    &province_name,
                                    &search_adcode,
                                    &district.name,
                                    &street.name,
                                    keyword,
                                    valid_search_center(street.center),
                                    || {
                                        should_abort_city_fetch(
                                            &city_code,
                                            cancellable,
                                            stop_when_daily_enough,
                                            &app,
                                        ) || poi_district_unwanted(&city_code, &district.code)
                                    },
                                    |batch| {
                                        if debug {
                                            for poi in batch {
                                                ingest_count += 1;
                                                if ingest_count % DEBUG_CACHE_CHECK_EVERY != 0 {
                                                    continue;
                                                }
                                                let cached = state.with_db(|db| {
                                                    db.get_poi_by_id(&poi.poi_id).map(|item| item.is_some())
                                                })?;
                                                if should_debug_abort(
                                                    debug,
                                                    ingest_count,
                                                    cached,
                                                    keyword_done,
                                                ) {
                                                    let msg = debug_abort_message(
                                                        poi,
                                                        &district_code,
                                                        &street_name,
                                                        &keyword_owned,
                                                    );
                                                    eprintln!("[poi] debug abort {msg}");
                                                    std::process::exit(1);
                                                }
                                            }
                                        }
                                        if batch.is_empty() {
                                            return Ok(());
                                        }
                                        let mut already = 0usize;
                                        let mut fresh = 0usize;
                                        state.with_db(|db| {
                                            for poi in batch {
                                                if db.get_poi_by_id(&poi.poi_id)?.is_some() {
                                                    already += 1;
                                                } else {
                                                    fresh += 1;
                                                }
                                                db.upsert_poi(poi, &fetched_at)?;
                                            }
                                            Ok(())
                                        })?;
                                        city_total += batch.len();
                                        log_poi(
                                            log_kind,
                                            &format!(
                                                "spots city={city_code_ref} {district_code}/{street_name} keyword={keyword_owned} upsert={} already={} new={} total={}",
                                                batch.len(),
                                                already,
                                                fresh,
                                                city_total
                                            ),
                                        );
                                        emit_city_progress(&app, city_code_ref, batch.len(), city_total);
                                        Ok(())
                                    },
                                )
                                .await?;
                                part = fetched;
                                complete = done;
                                if finish_daily_prefetch_if_enough(&app, stop_when_daily_enough)
                                {
                                    return Ok(city_total);
                                }
                                if complete {
                                    break;
                                }
                            }

                            for poi in part {
                                if district_ids.insert(poi.poi_id.clone()) {
                                    district_part.push(poi.clone());
                                }
                                if seen_ids.insert(poi.poi_id.clone()) {
                                    collected.push(poi);
                                }
                            }

                            if complete {
                                progress.mark_done(&district.code, &street.name, keyword);
                                write_city_poi_progress(&root, city_code_ref, &progress)?;
                                if poi_debug_enabled() {
                                    eprintln!(
                                        "[poi] keyword done city={city_code} district={} street={} keyword={keyword}",
                                        district.code, street.name
                                    );
                                }
                            } else {
                                all_units_finished = false;
                                incomplete_keywords += 1;
                                log_poi(
                                    "retry",
                                    &format!(
                                        "keyword incomplete city={city_code} {}/{} {keyword}",
                                        district.name, street.name
                                    ),
                                );
                            }
                        }
                    }
                    if !cached_street_names.is_empty() {
                        log_poi(
                            "cached",
                            &format!(
                                "street {city_name}/{} skip={} {}",
                                district.name,
                                cached_street_names.len(),
                                cached_street_names.join(",")
                            ),
                        );
                    }

                    if !district_part.is_empty()
                        && all_street_keywords_done(&progress, district, &street_units)
                    {
                        write_district_pois_cache(&root, &district.code, &district_part)?;
                    }
                }

                let _ = delete_legacy_city_poi_backup(&root, city_code_ref);
                if let Some(center) = median_poi_center(&collected) {
                    let _ = write_city_center_cache(&root, city_code_ref, center);
                }

                if all_units_finished {
                    let wanted_district = wanted_poi_scope()
                        .filter(|scope| scope.city_code == city_code)
                        .and_then(|scope| scope.district_code);
                    if let Some(district) = wanted_district.as_deref() {
                        let still_wanted = units.iter().find(|unit| unit.code == district);
                        if let Some(district_ref) = still_wanted {
                            let streets = read_district_streets_cache(&root, district)
                                .unwrap_or_default();
                            if !all_street_keywords_done(&progress, district_ref, &streets) {
                                all_units_finished = false;
                            }
                        }
                    }
                }

                if all_units_finished {
                    log_poi(
                        "cached",
                        &format!(
                            "city {city_code_ref} {city_name} fetch=complete spots={} scope={}",
                            collected.len(),
                            wanted_poi_scope()
                                .filter(|scope| scope.city_code == city_code)
                                .and_then(|scope| scope.district_code)
                                .as_deref()
                                .unwrap_or("all")
                        ),
                    );
                    let recommendation = state.with_config(|c| c.recommendation.clone())?;
                    let _ = state.with_db(|db| {
                        try_lock_after_poi_fetch(db, &state.regions, &recommendation)
                    })?;
                    let city_wide = wanted_poi_scope()
                        .filter(|scope| scope.city_code == city_code)
                        .and_then(|scope| scope.district_code)
                        .is_none();
                    if city_wide {
                        write_city_poi_format(&root, city_code_ref, POI_CACHE_FORMAT)?;
                    }
                    return Ok(city_total);
                }

                if finish_daily_prefetch_if_enough(&app, stop_when_daily_enough) {
                    return Ok(city_total);
                }
                if cancellable && poi_fetch_superseded(&city_code) {
                    return Ok(city_total);
                }

                if city_total == 0 && collected.is_empty() && progress.done.is_empty() {
                    anyhow::bail!(
                        "未找到该城市的自然景点 POI。请确认高德 Key 已开通「Web 服务」权限（仅 JS API 无法拉取 POI）"
                    );
                }

                log_poi(
                    "retry",
                    &format!(
                        "city {city_code_ref} {city_name} remaining_keywords={incomplete_keywords} pass={city_pass}"
                    ),
                );
                tokio::time::sleep(std::time::Duration::from_millis(CITY_SWEEP_RETRY_DELAY_MS)).await;
            }
        }
        .await;

        if let Err(err) = &result {
            let message = err.to_string();
            eprintln!("[poi] city failed code={city_code}: {err:#}");
            set_prefetch_error(message.clone());
            mark_amap_session_dead(&app, &message);
            let _ = app.emit(
                "poi-city-error",
                serde_json::json!({ "cityCode": city_code, "error": message }),
            );
            let _ = app.emit("poi-prefetch-error", message);
        }

        {
            let mut running = CITY_FETCH_RUNNING.lock().unwrap();
            running.remove(&city_code);
        }

        if let Ok(total) = result {
            let _ = app.emit(
                "poi-city-done",
                serde_json::json!({ "cityCode": city_code, "total": total }),
            );
        }
    });

    true
}

pub async fn fetch_city_center(amap_key: &str, city_code: &str) -> Result<(f64, f64)> {
    let districts = fetch_amap_districts(amap_key, city_code, 0).await?;
    let center = districts
        .into_iter()
        .find_map(|d| parse_center(&d.center))
        .ok_or_else(|| anyhow::anyhow!("未找到城市中心坐标"))?;
    Ok((center[0], center[1]))
}

pub async fn fetch_city_districts(amap_key: &str, city_code: &str) -> Result<Vec<DistrictRef>> {
    let mut districts = collect_county_districts(
        &fetch_amap_districts(amap_key, city_code, 1).await?,
        city_code,
    );
    if districts.is_empty() {
        districts = collect_county_districts(
            &fetch_amap_districts(amap_key, city_code, 2).await?,
            city_code,
        );
    }
    districts.sort_by(|a, b| a.code.cmp(&b.code));
    Ok(districts)
}

pub async fn fetch_district_streets(
    amap_key: &str,
    district_code: &str,
) -> Result<Vec<DistrictRef>> {
    let items = fetch_amap_districts(amap_key, district_code, 1).await?;
    let mut streets = collect_streets(&items);
    streets.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(streets)
}

pub async fn locate_province_from_amap(
    amap_key: &str,
    longitude: Option<f64>,
    latitude: Option<f64>,
) -> Result<String> {
    if amap_key.trim().is_empty() {
        anyhow::bail!("高德 API Key 未配置");
    }
    if let (Some(lng), Some(lat)) = (longitude, latitude) {
        return fetch_province_by_regeo(amap_key, lng, lat).await;
    }
    fetch_province_by_ip(amap_key).await
}

async fn fetch_province_by_regeo(amap_key: &str, longitude: f64, latitude: f64) -> Result<String> {
    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()?;
    let url = format!(
        "https://restapi.amap.com/v3/geocode/regeo?location={longitude},{latitude}&extensions=base&key={amap_key}"
    );
    let label = format!("regeo-province loc={longitude:.4},{latitude:.4}");
    let body = amap_get_text(&client, &url, &label).await?;
    let resp: AmapRegeoResponse = serde_json::from_str(&body)?;
    if resp.status != "1" {
        let info = resp.info.unwrap_or_else(|| "unknown".into());
        anyhow::bail!("{}", describe_amap_error("高德逆地理编码", &info));
    }
    let province = resp
        .regeocode
        .and_then(|r| r.address_component)
        .map(|c| c.province)
        .unwrap_or_default();
    if province.is_empty() {
        anyhow::bail!("无法根据坐标识别省份");
    }
    Ok(province)
}

async fn fetch_province_by_ip(amap_key: &str) -> Result<String> {
    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .local_address(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED))
        .build()?;
    let key = urlencoding::encode(amap_key.trim());
    let url = format!("https://restapi.amap.com/v3/ip?key={key}");
    let body = amap_get_text(&client, &url, "ip").await?;
    let resp: AmapIpResponse = serde_json::from_str(&body)?;
    if resp.status != "1" {
        let info = resp.info.unwrap_or_else(|| "unknown".into());
        if info == "INVALID_USER_KEY" {
            anyhow::bail!(
                "高德 IP 定位失败: Key 无效。请确认填写的是 Web 服务 Key，并在控制台开通「IP定位」。"
            );
        }
        anyhow::bail!("{}", describe_amap_error("高德 IP 定位", &info));
    }
    if resp.province.is_empty() {
        anyhow::bail!("无法识别当前省份。请关闭 VPN / iCloud 专用代理后重试，或手动勾选省份。");
    }
    Ok(resp.province)
}

pub async fn resolve_location(
    regions: &Regions,
    amap_key: &str,
    longitude: f64,
    latitude: f64,
) -> Result<ResolvedLocation> {
    if amap_key.is_empty() {
        anyhow::bail!("高德 API Key 未配置");
    }
    let cache_key = regeo_cache_key(longitude, latitude);
    if let Some(cached) = regeo_cache_get(&cache_key) {
        log_poi(
            "cached",
            &format!("api regeo loc={cache_key} city={}", cached.city_code),
        );
        return Ok(cached);
    }
    log_poi("network", &format!("api regeo loc={cache_key}"));
    let amap_key = amap_key.to_string();
    let label = format!("regeo loc={cache_key}");
    let body = singleflight(&REGEO_FLIGHT, cache_key.clone(), &label, || {
        let amap_key = amap_key.clone();
        let label = label.clone();
        async move {
            let client = Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()?;
            let url = format!(
                "https://restapi.amap.com/v3/geocode/regeo?location={longitude},{latitude}&extensions=base&key={amap_key}"
            );
            amap_get_text(&client, &url, &label).await
        }
    })
    .await?;
    let resolved = location_from_regeo(regions, &body)?;
    regeo_cache_put(cache_key, resolved.clone());
    Ok(resolved)
}

fn location_from_regeo(regions: &Regions, body: &str) -> Result<ResolvedLocation> {
    let resp: AmapRegeoResponse = serde_json::from_str(body)?;
    if resp.status != "1" {
        let info = resp.info.unwrap_or_else(|| "unknown".into());
        anyhow::bail!("{}", describe_amap_error("高德逆地理编码", &info));
    }
    let component = resp
        .regeocode
        .and_then(|item| item.address_component)
        .ok_or_else(|| anyhow::anyhow!("未解析到当前位置所属行政区"))?;
    let (province_name, city_code, city_name) = regions
        .find_city_by_adcode(&component.adcode)
        .or_else(|| regions.find_city_by_names(&component.province, &component.city))
        .ok_or_else(|| anyhow::anyhow!("当前位置不在支持的城市列表中"))?;
    let district_level = !component.adcode.is_empty()
        && component.adcode != city_code
        && !component.adcode.ends_with("00");
    Ok(ResolvedLocation {
        province_name,
        city_code,
        city_name,
        district_code: if district_level {
            component.adcode
        } else {
            String::new()
        },
        district_name: if district_level {
            component.district
        } else {
            String::new()
        },
        street_name: component.township,
    })
}

async fn fetch_amap_districts(
    amap_key: &str,
    keywords: &str,
    subdistrict: u8,
) -> Result<Vec<AmapDistrict>> {
    if amap_key.is_empty() {
        anyhow::bail!("高德 API Key 未配置");
    }
    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()?;
    let url = format!(
        "https://restapi.amap.com/v3/config/district?keywords={keywords}&subdistrict={subdistrict}&extensions=base&key={amap_key}"
    );
    let label = format!("district keywords={keywords} subdistrict={subdistrict}");
    let body = amap_get_text(&client, &url, &label).await?;
    let resp: AmapDistrictResponse = serde_json::from_str(&body)?;
    if resp.status != "1" {
        let info = resp.info.unwrap_or_else(|| "unknown".into());
        anyhow::bail!("{}", describe_amap_error("高德行政区查询", &info));
    }
    Ok(resp.districts.unwrap_or_default())
}

fn collect_county_districts(items: &[AmapDistrict], city_code: &str) -> Vec<DistrictRef> {
    let mut result = Vec::new();
    collect_county_districts_into(items, city_code, &mut result);
    result
}

fn collect_county_districts_into(
    items: &[AmapDistrict],
    city_code: &str,
    result: &mut Vec<DistrictRef>,
) {
    for item in items {
        if is_county_level(&item.level, &item.name)
            && usable_district_adcode(city_code, &item.adcode, &item.name)
            && !result.iter().any(|d| d.code == item.adcode)
        {
            if let Some(center) = parse_center(&item.center) {
                result.push(DistrictRef {
                    code: item.adcode.clone(),
                    name: item.name.clone(),
                    center,
                });
            }
        }
        collect_county_districts_into(&item.districts, city_code, result);
    }
}

fn collect_streets(items: &[AmapDistrict]) -> Vec<DistrictRef> {
    let mut result = Vec::new();
    collect_streets_into(items, &mut result);
    result
}

fn collect_streets_into(items: &[AmapDistrict], result: &mut Vec<DistrictRef>) {
    for item in items {
        if is_street_level(&item.level) && !item.name.is_empty() {
            if let Some(center) = parse_center(&item.center) {
                if !result.iter().any(|street| street.name == item.name) {
                    result.push(DistrictRef {
                        code: item.name.clone(),
                        name: item.name.clone(),
                        center,
                    });
                }
            }
        }
        collect_streets_into(&item.districts, result);
    }
}

fn is_street_level(level: &str) -> bool {
    level == "street"
}

fn usable_district_adcode(city_code: &str, adcode: &str, name: &str) -> bool {
    let adcode = adcode.trim();
    let name = name.trim();
    if adcode.is_empty() || name.is_empty() || name == "市辖区" {
        return false;
    }
    if adcode == city_code || adcode == amap_search_adcode(city_code) {
        return false;
    }
    if adcode.ends_with("0000") {
        return false;
    }
    true
}

fn sanitize_city_districts(list: &[DistrictRef], city_code: &str) -> Vec<DistrictRef> {
    list.iter()
        .filter(|district| usable_district_adcode(city_code, &district.code, &district.name))
        .cloned()
        .collect()
}

fn is_county_level(level: &str, name: &str) -> bool {
    if name.is_empty() || name == "市辖区" {
        return false;
    }
    if level == "street" || level == "city" || level == "province" || level == "country" {
        return false;
    }
    if level == "district" {
        return true;
    }
    name.ends_with('区')
        || name.ends_with('县')
        || name.ends_with('旗')
        || name.ends_with("自治县")
        || name.ends_with("自治旗")
}

fn parse_center(center: &str) -> Option<[f64; 2]> {
    let parts: Vec<&str> = center.split(',').collect();
    if parts.len() != 2 {
        return None;
    }
    Some([parts[0].parse().ok()?, parts[1].parse().ok()?])
}

fn pick_best_cover_url(photos: Option<&[AmapPhoto]>) -> String {
    let picked = photos
        .and_then(|photos| {
            photos
                .iter()
                .max_by_key(|ph| photo_url_score(&ph.url))
                .map(|ph| ph.url.clone())
        })
        .unwrap_or_default();
    normalize_cover_url(&picked)
}

/// Upgrade low-res showpic thumbnails to the `?type=pic` variant when possible.
pub fn normalize_cover_url(url: &str) -> String {
    if url.is_empty() {
        return String::new();
    }
    let mut url = url.to_string();
    if let Some(rest) = url.strip_prefix("http://") {
        url = format!("https://{rest}");
    }
    if url.contains("showpic/") && !url.contains("type=pic") {
        if url.contains('?') {
            format!("{url}&type=pic")
        } else {
            format!("{url}?type=pic")
        }
    } else {
        url
    }
}

pub fn merge_cover_url(existing: &str, incoming: &str) -> String {
    let existing = normalize_cover_url(existing);
    let incoming = normalize_cover_url(incoming);
    if incoming.is_empty() {
        existing
    } else if existing.is_empty() {
        incoming
    } else if photo_url_score(&incoming) > photo_url_score(&existing) {
        incoming
    } else {
        existing
    }
}

pub fn normalize_poi_cover(mut poi: PoiRecord) -> PoiRecord {
    poi.cover_url = normalize_cover_url(&poi.cover_url);
    poi
}

fn split_sub_poi_name(name: &str) -> Option<(&str, &str)> {
    let (index, ch) = name
        .char_indices()
        .find(|(_, c)| matches!(c, '-' | '—' | '－' | '–'))?;
    if index == 0 {
        return None;
    }
    let child_start = index + ch.len_utf8();
    if child_start >= name.len() {
        return None;
    }
    let parent = name[..index].trim();
    let child = name[child_start..].trim();
    if parent.chars().count() < 2 || child.is_empty() {
        return None;
    }
    Some((parent, child))
}

pub fn is_secondary_poi_name(name: &str) -> bool {
    split_sub_poi_name(name).is_some()
}

const DENIED_TYPE_MARKERS: &[&str] = &[
    "交通设施",
    "停车场",
    "道路附属",
    "公司企业",
    "科教文化",
    "汽车服务",
    "热点地名",
    "商务住宅",
    "住宿服务",
    "餐饮服务",
    "购物服务",
];

const DENIED_NAME_MARKERS: &[&str] = &[
    "服务区",
    "停车场",
    "培训",
    "驾校",
    "物流",
    "速运",
    "快递",
    "分拨",
    "仓库",
    "村民委员会",
    "村委会",
    "居民委员会",
    "居委会",
    "街道办事处",
    "人民政府",
    "镇政府",
    "乡政府",
    "派出所",
    "党群服务",
    "便民服务中心",
    "社区服务中心",
    "政务服务",
    "政府机构",
    "政府机关",
    "住宅区",
    "住宅小区",
    "小区",
    "公寓",
    "别墅",
    "住宅",
    "家园",
    "新村",
    "楼盘",
    "商品房",
    "有限公司",
    "公司",
    "酒店",
    "宾馆",
    "饭店",
    "广告",
    "石油",
    "燃气",
    "加油站",
    "餐饮",
    "美食",
    "大闸蟹",
    "特产",
];

const ALLOWED_TYPE_MARKERS: &[&str] = &[
    "公园广场",
    "植物园",
    "城市广场",
    "风景名胜",
    "旅游景点",
    "世界遗产",
    "海滩",
    "观景点",
    "湖泊",
    "湿地",
    "自然保护区",
    "地质公园",
    "山峰",
    "风景区",
    "公园",
];

const ALLOWED_NAME_MARKERS: &[&str] = &[
    "森林公园",
    "植物园",
    "风景区",
    "湿地",
    "名胜",
    "景区",
    "古镇",
    "公园",
];

const RESIDENTIAL_NAME_SUFFIXES: &[&str] = &["花园", "名苑", "华庭", "嘉园", "佳园"];
const SCENIC_NAME_KEEP: &[&str] = &["公园", "风景", "景区", "名胜", "植物", "园林"];

pub fn is_non_nature_poi(poi: &PoiRecord) -> bool {
    is_non_nature_text(&poi.name, &poi.types)
}

fn is_residential_compound_name(name: &str) -> bool {
    if SCENIC_NAME_KEEP.iter().any(|marker| name.contains(marker)) {
        return false;
    }
    RESIDENTIAL_NAME_SUFFIXES
        .iter()
        .any(|suffix| name.ends_with(suffix))
}

fn has_marker(text: &str, markers: &[&str]) -> bool {
    markers.iter().any(|marker| text.contains(marker))
}

fn is_non_nature_text(name: &str, types: &str) -> bool {
    if has_marker(types, DENIED_TYPE_MARKERS) {
        return true;
    }
    if has_marker(name, DENIED_NAME_MARKERS) || has_marker(types, DENIED_NAME_MARKERS) {
        return true;
    }
    if is_residential_compound_name(name) {
        return true;
    }
    if has_marker(types, ALLOWED_TYPE_MARKERS) || has_marker(name, ALLOWED_NAME_MARKERS) {
        return false;
    }
    true
}

pub fn filter_primary_pois(pois: Vec<PoiRecord>) -> Vec<PoiRecord> {
    pois.into_iter()
        .filter(|poi| !is_secondary_poi_name(&poi.name) && !is_non_nature_poi(poi))
        .collect()
}

const SUBSIDIARY_NEAR_KM: f64 = 5.0;

pub fn filter_explore_subsidiaries(pois: Vec<PoiRecord>) -> Vec<PoiRecord> {
    filter_explore_subsidiaries_with(pois, &[])
}

pub fn filter_explore_subsidiaries_with(
    pois: Vec<PoiRecord>,
    extra_parents: &[PoiRecord],
) -> Vec<PoiRecord> {
    let keep: Vec<bool> = {
        let universe: Vec<&PoiRecord> = pois.iter().chain(extra_parents.iter()).collect();
        pois.iter()
            .map(|poi| !is_explore_subsidiary(poi, &universe))
            .collect()
    };
    pois.into_iter()
        .zip(keep)
        .filter_map(|(poi, keep)| keep.then_some(poi))
        .collect()
}

fn is_explore_subsidiary(poi: &PoiRecord, universe: &[&PoiRecord]) -> bool {
    if !poi.parent_id.is_empty()
        && universe
            .iter()
            .any(|other| other.poi_id == poi.parent_id && other.poi_id != poi.poi_id)
    {
        return true;
    }
    universe
        .iter()
        .any(|other| name_prefix_near_parent(poi, other))
}

fn name_prefix_near_parent(child: &PoiRecord, parent: &PoiRecord) -> bool {
    if child.poi_id == parent.poi_id {
        return false;
    }
    if parent.name.chars().count() < 3 || child.name == parent.name {
        return false;
    }
    if !child.name.starts_with(&parent.name) {
        return false;
    }
    haversine_km(
        child.longitude,
        child.latitude,
        parent.longitude,
        parent.latitude,
    ) <= SUBSIDIARY_NEAR_KM
}

fn haversine_km(lng1: f64, lat1: f64, lng2: f64, lat2: f64) -> f64 {
    let to_rad = |value: f64| value * std::f64::consts::PI / 180.0;
    let d_lat = to_rad(lat2 - lat1);
    let d_lng = to_rad(lng2 - lng1);
    let a = (d_lat / 2.0).sin().powi(2)
        + to_rad(lat1).cos() * to_rad(lat2).cos() * (d_lng / 2.0).sin().powi(2);
    6371.0 * 2.0 * a.sqrt().atan2((1.0 - a).sqrt())
}

fn photo_url_score(url: &str) -> u64 {
    let mut score = inferred_pixel_area(url);
    if url.contains("aos-comment.amap.com") {
        score += 10_000_000;
    }
    if url.contains("type=pic") {
        score += 1_000_000;
    }
    score
}

fn inferred_pixel_area(url: &str) -> u64 {
    let mut best = 0u64;
    let bytes = url.as_bytes();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'_' {
            if let Some((w, len_w)) = parse_usize_at(&url[i + 1..]) {
                let rest = &url[i + 1 + len_w..];
                if rest.starts_with('_') {
                    if let Some((h, _)) = parse_usize_at(&rest[1..]) {
                        if (200..=10_000).contains(&w) && (200..=10_000).contains(&h) {
                            best = best.max((w as u64) * (h as u64));
                        }
                    }
                }
            }
        }
        i += 1;
    }
    if best > 0 {
        return best;
    }
    if url.contains("type=pic") {
        return 1440 * 1080;
    }
    if url.contains("showpic/") {
        return 500 * 375;
    }
    0
}

fn parse_usize_at(text: &str) -> Option<(usize, usize)> {
    let mut len = 0;
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            len += ch.len_utf8();
        } else {
            break;
        }
    }
    if len == 0 {
        return None;
    }
    text[..len].parse().ok().map(|n| (n, len))
}

fn amap_search_adcode(city_code: &str) -> &str {
    match city_code {
        "110100" => "110000",
        "120100" => "120000",
        "310100" => "310000",
        "500100" => "500000",
        other => other,
    }
}

fn city_adcode_prefix(city_code: &str) -> &str {
    let search_code = amap_search_adcode(city_code);
    if search_code.len() >= 6 && search_code.ends_with("0000") {
        return &search_code[..2];
    }
    if search_code.len() >= 4 && search_code.ends_with("00") {
        return &search_code[..4];
    }
    search_code
}

fn adcode_in_city(poi_adcode: &str, city_code: &str) -> bool {
    let prefix = city_adcode_prefix(city_code);
    !poi_adcode.is_empty() && poi_adcode.starts_with(prefix)
}

fn city_name_matches(poi_cityname: &str, city_name: &str) -> bool {
    if poi_cityname.is_empty() || city_name.is_empty() {
        return false;
    }
    let expected = city_name.trim_end_matches('市');
    poi_cityname == city_name || poi_cityname.trim_end_matches('市') == expected
}

fn amap_poi_in_city(poi: &AmapPoi, city_code: &str, city_name: &str) -> bool {
    if adcode_in_city(&poi.adcode, city_code) {
        return true;
    }
    if poi.adcode.is_empty() {
        return city_name_matches(&poi.cityname, city_name);
    }
    false
}

fn amap_poi_in_search_area(
    poi: &AmapPoi,
    search_adcode: &str,
    district_name: &str,
    city_code: &str,
    city_name: &str,
) -> bool {
    if !amap_poi_in_city(poi, city_code, city_name) {
        return false;
    }
    if search_adcode == city_code
        || search_adcode == amap_search_adcode(city_code)
        || district_name.is_empty()
    {
        return true;
    }
    if !poi.adcode.is_empty() {
        if poi.adcode == search_adcode {
            return true;
        }
        if !district_name.is_empty()
            && (poi.address.contains(district_name) || poi.name.contains(district_name))
        {
            return true;
        }
        return false;
    }
    district_name.is_empty()
        || poi.address.contains(district_name)
        || poi.name.contains(district_name)
}

pub async fn search_keyword_pois(
    amap_key: &str,
    city_code: &str,
    city_name: &str,
    province_name: &str,
    keyword: &str,
) -> Result<Vec<PoiRecord>> {
    if amap_key.trim().is_empty() || keyword.trim().is_empty() {
        return Ok(Vec::new());
    }
    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()?;
    let search_adcode = amap_search_adcode(city_code);
    let (query, types) = search_query_for_keyword("", keyword.trim());
    let page = fetch_amap_page(&client, amap_key, search_adcode, &query, types, 1).await?;
    let mapped: Vec<PoiRecord> = page
        .pois
        .iter()
        .map(|item| normalize_poi_cover(map_amap_poi(item, city_code, city_name, province_name)))
        .collect();
    Ok(filter_primary_pois(mapped))
}

fn map_amap_poi(p: &AmapPoi, city_code: &str, city_name: &str, province_name: &str) -> PoiRecord {
    PoiRecord {
        poi_id: p.id.clone(),
        name: p.name.clone(),
        city_code: city_code.into(),
        city_name: city_name.into(),
        province_name: province_name.into(),
        latitude: p
            .location
            .split(',')
            .nth(1)
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.0),
        longitude: p
            .location
            .split(',')
            .next()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.0),
        address: p.address.clone(),
        types: p.type_.clone(),
        cover_url: pick_best_cover_url(p.photos.as_deref()),
        parent_id: p.parent.clone(),
        scenic_level: scenic_level_label(&p.keytag, &p.biz_ext.level),
        rating: p.biz_ext.rating.clone(),
        open_time: poi_open_time(&p.biz_ext),
        tel: p.tel.clone(),
        website: p.website.clone(),
        district_code: district_code_from_adcode(&p.adcode, city_code),
        district_name: p.adname.clone(),
        favorited: false,
        visited: false,
        spot_id: None,
    }
}

fn scenic_level_label(keytag: &str, amap_level: &str) -> String {
    for grade in ["5A", "4A", "3A", "2A"] {
        if keytag.contains(grade) {
            return format!("{grade}景区");
        }
    }
    match amap_level.chars().filter(|c| *c == 'A').count() {
        5 => "5A景区".into(),
        4 => "4A景区".into(),
        3 => "3A景区".into(),
        2 => "2A景区".into(),
        _ => String::new(),
    }
}

fn poi_open_time(biz: &AmapBizExt) -> String {
    if !biz.opentime2.is_empty() {
        biz.opentime2.clone()
    } else {
        biz.open_time.clone()
    }
}

fn district_code_from_adcode(adcode: &str, city_code: &str) -> String {
    if adcode.is_empty() || adcode == city_code || adcode == amap_search_adcode(city_code) {
        return String::new();
    }
    if adcode_in_city(adcode, city_code) {
        adcode.to_string()
    } else {
        String::new()
    }
}

fn district_pois_cache_path(storage_root: &Path, district_code: &str) -> std::path::PathBuf {
    poi_cache_dir(storage_root).join(format!("{district_code}.pois.json"))
}

fn legacy_city_poi_backup_path(storage_root: &Path, city_code: &str) -> std::path::PathBuf {
    poi_cache_dir(storage_root).join(format!("{city_code}.json"))
}

pub fn read_district_pois_cache(
    storage_root: &Path,
    district_code: &str,
) -> Option<Vec<PoiRecord>> {
    let text =
        std::fs::read_to_string(district_pois_cache_path(storage_root, district_code)).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_district_pois_cache(
    storage_root: &Path,
    district_code: &str,
    collected: &[PoiRecord],
) -> Result<()> {
    std::fs::create_dir_all(poi_cache_dir(storage_root))?;
    std::fs::write(
        district_pois_cache_path(storage_root, district_code),
        serde_json::to_string_pretty(collected)?,
    )?;
    Ok(())
}

fn delete_district_pois_cache(storage_root: &Path, district_code: &str) -> Result<()> {
    let path = district_pois_cache_path(storage_root, district_code);
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

fn delete_legacy_city_poi_backup(storage_root: &Path, city_code: &str) -> Result<()> {
    let path = legacy_city_poi_backup_path(storage_root, city_code);
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

pub fn poi_search_units(city_code: &str, districts: &[DistrictRef]) -> Vec<DistrictRef> {
    if districts.is_empty() {
        return vec![DistrictRef {
            code: city_code.to_string(),
            name: String::new(),
            center: [0.0, 0.0],
        }];
    }
    districts.to_vec()
}

fn search_adcode_for_unit(city_code: &str, unit: &DistrictRef) -> String {
    if unit.code == city_code {
        amap_search_adcode(city_code).to_string()
    } else {
        unit.code.clone()
    }
}

const POI_CACHE_FORMAT: u32 = 6;

fn city_poi_format_path(storage_root: &Path, city_code: &str) -> std::path::PathBuf {
    poi_cache_dir(storage_root).join(format!("{city_code}.format.json"))
}

fn city_poi_format(storage_root: &Path, city_code: &str) -> u32 {
    std::fs::read_to_string(city_poi_format_path(storage_root, city_code))
        .ok()
        .and_then(|text| serde_json::from_str::<u32>(&text).ok())
        .unwrap_or(1)
}

fn write_city_poi_format(storage_root: &Path, city_code: &str, format: u32) -> Result<()> {
    std::fs::create_dir_all(poi_cache_dir(storage_root))?;
    std::fs::write(
        city_poi_format_path(storage_root, city_code),
        serde_json::to_string(&format)?,
    )?;
    Ok(())
}

fn delete_city_poi_format(storage_root: &Path, city_code: &str) -> Result<()> {
    let path = city_poi_format_path(storage_root, city_code);
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

fn city_poi_progress_path(storage_root: &Path, city_code: &str) -> std::path::PathBuf {
    poi_cache_dir(storage_root).join(format!("{city_code}.progress.json"))
}

fn read_city_poi_progress(storage_root: &Path, city_code: &str) -> Option<CityPoiProgress> {
    let text = std::fs::read_to_string(city_poi_progress_path(storage_root, city_code)).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_city_poi_progress(
    storage_root: &Path,
    city_code: &str,
    progress: &CityPoiProgress,
) -> Result<()> {
    std::fs::create_dir_all(poi_cache_dir(storage_root))?;
    std::fs::write(
        city_poi_progress_path(storage_root, city_code),
        serde_json::to_string_pretty(progress)?,
    )?;
    Ok(())
}

fn delete_city_poi_progress(storage_root: &Path, city_code: &str) -> Result<()> {
    let path = city_poi_progress_path(storage_root, city_code);
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

fn all_street_keywords_done(
    progress: &CityPoiProgress,
    district: &DistrictRef,
    streets: &[DistrictRef],
) -> bool {
    street_search_units(district, streets)
        .iter()
        .all(|street| pending_keywords(progress, &district.code, &street.name).is_empty())
}

fn pending_keywords(
    progress: &CityPoiProgress,
    district_code: &str,
    street_name: &str,
) -> Vec<&'static str> {
    POI_KEYWORDS
        .iter()
        .copied()
        .filter(|keyword| !progress.is_done(district_code, street_name, keyword))
        .collect()
}

fn keyword_log_kind(resume: bool, city_pass: u32, attempt: u32) -> &'static str {
    if resume || city_pass > 1 || attempt > 0 {
        "retry"
    } else {
        "network"
    }
}

fn is_unrecoverable_amap_error(message: &str) -> bool {
    const NEEDLES: &[&str] = &[
        "DAILY_QUERY_OVER_LIMIT",
        "USER_DAILY_QUERY_OVER_LIMIT",
        "INVALID_USER_KEY",
        "INSUFFICIENT_PRIVILEGES",
        "USER_KEY_RECYCLED",
        "USER_OVERDUE",
        "今日调用量已超额",
        "Key 无效",
        "权限不足",
        "API Key 未配置",
    ];
    NEEDLES.iter().any(|needle| message.contains(needle))
}

pub fn city_poi_caches_complete(storage_root: &Path, city_code: &str) -> bool {
    city_poi_format(storage_root, city_code) >= POI_CACHE_FORMAT
}

pub fn district_poi_fetch_complete(
    storage_root: &Path,
    city_code: &str,
    district_code: &str,
) -> bool {
    if city_poi_caches_complete(storage_root, city_code) {
        return true;
    }
    let Some(progress) = read_city_poi_progress(storage_root, city_code) else {
        return false;
    };
    let streets = read_district_streets_cache(storage_root, district_code).unwrap_or_default();
    let district = DistrictRef {
        code: district_code.to_string(),
        name: String::new(),
        center: [0.0, 0.0],
    };
    !progress.done.is_empty() && all_street_keywords_done(&progress, &district, &streets)
}

fn poi_cache_dir(storage_root: &Path) -> std::path::PathBuf {
    crate::config::cache_root(storage_root).join("poi")
}

pub fn bundled_poi_cache_dir(app: &AppHandle) -> std::path::PathBuf {
    let resource = app
        .path()
        .resource_dir()
        .ok()
        .map(|dir| dir.join("resources").join("poi-cache"));
    if let Some(path) = resource.filter(|path| path.exists()) {
        return path;
    }
    crate::config::crate_dir().join("resources/poi-cache")
}

pub fn seed_bundled_poi_cache(
    app: &AppHandle,
    storage_root: &Path,
    db: &crate::db::Database,
) -> Result<usize> {
    let bundled = bundled_poi_cache_dir(app);
    let dest = poi_cache_dir(storage_root);
    std::fs::create_dir_all(&dest)?;
    let mut copied = 0usize;
    if bundled.exists() {
        for entry in std::fs::read_dir(&bundled)? {
            let path = entry?.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name() else {
                continue;
            };
            let target = dest.join(name);
            let name = name.to_string_lossy();
            let replace_bad_districts = name
                .strip_suffix(".districts.json")
                .map(|code| target.exists() && read_city_districts_cache(storage_root, code).is_none())
                .unwrap_or(false);
            if target.exists() && !replace_bad_districts {
                continue;
            }
            std::fs::copy(&path, &target)?;
            copied += 1;
        }
    }
    let imported = import_poi_json_caches(storage_root, db)?;
    if copied > 0 || imported > 0 {
        log_poi(
            "cached",
            &format!("seed poi-cache files={copied} imported={imported}"),
        );
    }
    Ok(imported)
}

fn import_poi_json_caches(storage_root: &Path, db: &crate::db::Database) -> Result<usize> {
    let dir = poi_cache_dir(storage_root);
    if !dir.exists() {
        return Ok(0);
    }
    let fetched_at = chrono::Local::now().to_rfc3339();
    let mut imported = 0usize;
    for entry in std::fs::read_dir(&dir)? {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.ends_with(".pois.json") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(pois) = serde_json::from_str::<Vec<PoiRecord>>(&text) else {
            continue;
        };
        for poi in pois {
            if db.get_poi_by_id(&poi.poi_id)?.is_some() {
                continue;
            }
            db.upsert_poi(&poi, &fetched_at)?;
            imported += 1;
        }
    }
    Ok(imported)
}

fn city_center_cache_path(storage_root: &Path, city_code: &str) -> std::path::PathBuf {
    poi_cache_dir(storage_root).join(format!("{city_code}.center.json"))
}

fn city_districts_cache_path(storage_root: &Path, city_code: &str) -> std::path::PathBuf {
    poi_cache_dir(storage_root).join(format!("{city_code}.districts.json"))
}

fn district_streets_cache_path(storage_root: &Path, district_code: &str) -> std::path::PathBuf {
    poi_cache_dir(storage_root).join(format!("{district_code}.streets.json"))
}

pub fn median_poi_center(pois: &[PoiRecord]) -> Option<[f64; 2]> {
    let mut points: Vec<[f64; 2]> = pois
        .iter()
        .filter(|poi| poi.latitude != 0.0 || poi.longitude != 0.0)
        .map(|poi| [poi.longitude, poi.latitude])
        .collect();
    if points.is_empty() {
        return None;
    }
    points.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal));
    let lng = points[points.len() / 2][0];
    points.sort_by(|a, b| a[1].partial_cmp(&b[1]).unwrap_or(std::cmp::Ordering::Equal));
    let lat = points[points.len() / 2][1];
    Some([lng, lat])
}

pub fn read_city_center_cache(storage_root: &Path, city_code: &str) -> Option<[f64; 2]> {
    let text = std::fs::read_to_string(city_center_cache_path(storage_root, city_code)).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write_city_center_cache(
    storage_root: &Path,
    city_code: &str,
    center: [f64; 2],
) -> Result<()> {
    std::fs::create_dir_all(poi_cache_dir(storage_root))?;
    std::fs::write(
        city_center_cache_path(storage_root, city_code),
        serde_json::to_string(&center)?,
    )?;
    Ok(())
}

pub fn read_city_districts_cache(storage_root: &Path, city_code: &str) -> Option<Vec<DistrictRef>> {
    let text = std::fs::read_to_string(city_districts_cache_path(storage_root, city_code)).ok()?;
    let list: Vec<DistrictRef> = serde_json::from_str(&text).ok()?;
    let clean = sanitize_city_districts(&list, city_code);
    if clean.is_empty() {
        None
    } else {
        Some(clean)
    }
}

pub fn bundled_city_districts(app: &AppHandle, city_code: &str) -> Option<Vec<DistrictRef>> {
    let path = bundled_poi_cache_dir(app).join(format!("{city_code}.districts.json"));
    let text = std::fs::read_to_string(path).ok()?;
    let list: Vec<DistrictRef> = serde_json::from_str(&text).ok()?;
    let clean = sanitize_city_districts(&list, city_code);
    if clean.is_empty() {
        None
    } else {
        Some(clean)
    }
}

pub fn bundled_district_streets(app: &AppHandle, district_code: &str) -> Option<Vec<DistrictRef>> {
    let path = bundled_poi_cache_dir(app).join(format!("{district_code}.streets.json"));
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write_city_districts_cache(
    storage_root: &Path,
    city_code: &str,
    districts: &[DistrictRef],
) -> Result<()> {
    std::fs::create_dir_all(poi_cache_dir(storage_root))?;
    std::fs::write(
        city_districts_cache_path(storage_root, city_code),
        serde_json::to_string(districts)?,
    )?;
    Ok(())
}

pub fn read_district_streets_cache(
    storage_root: &Path,
    district_code: &str,
) -> Option<Vec<DistrictRef>> {
    let text =
        std::fs::read_to_string(district_streets_cache_path(storage_root, district_code)).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write_district_streets_cache(
    storage_root: &Path,
    district_code: &str,
    streets: &[DistrictRef],
) -> Result<()> {
    std::fs::create_dir_all(poi_cache_dir(storage_root))?;
    std::fs::write(
        district_streets_cache_path(storage_root, district_code),
        serde_json::to_string(streets)?,
    )?;
    Ok(())
}

fn city_has_prefetch_data(app: &AppHandle, city_code: &str) -> bool {
    let state = app.state::<crate::state::AppState>();
    state
        .storage_root()
        .map(|root| city_poi_caches_complete(&root, city_code))
        .unwrap_or(false)
}

pub fn needs_poi_prefetch(app: &AppHandle) -> Result<bool> {
    let state = app.state::<crate::state::AppState>();
    let onboarding = state.with_config(|c| c.onboarding_complete)?;
    if !onboarding {
        return Ok(false);
    }

    let amap_key = state.effective_amap_key();
    if amap_key.trim().is_empty() {
        log_poi("skip", "prefetch skip (amap key empty or unreachable)");
        return Ok(false);
    }

    let recommendation = state.with_config(|c| c.recommendation.clone())?;
    let city_codes = resolve_city_codes(&state.regions, &recommendation);
    if city_codes.is_empty() {
        return Ok(false);
    }

    if daily_prefetch_has_enough(app) {
        return Ok(false);
    }

    Ok(city_codes
        .iter()
        .any(|code| !city_has_prefetch_data(app, code)))
}

pub fn maybe_start_prefetch(app: AppHandle) -> Result<bool> {
    match needs_poi_prefetch(&app) {
        Ok(false) => {
            log_poi(
                "cached",
                "prefetch skip (daily pool already has more than 10 spots, cities complete, or onboarding incomplete)",
            );
            Ok(false)
        }
        Ok(true) => {
            let state = app.state::<crate::state::AppState>();
            let recommendation = state.with_config(|c| c.recommendation.clone())?;
            let city_codes = resolve_city_codes(&state.regions, &recommendation);
            log_poi(
                "network",
                &format!("prefetch needed cities={}", city_codes.len()),
            );
            spawn_prefetch(app, city_codes);
            Ok(true)
        }
        Err(err) => {
            set_prefetch_error(err.to_string());
            Err(err)
        }
    }
}

pub fn is_prefetch_running() -> bool {
    PREFETCH_RUNNING.load(Ordering::SeqCst)
}

pub fn last_prefetch_error() -> Option<String> {
    LAST_PREFETCH_ERROR.lock().unwrap().clone()
}

fn set_prefetch_error(message: String) {
    *LAST_PREFETCH_ERROR.lock().unwrap() = Some(message);
}

fn clear_prefetch_error() {
    *LAST_PREFETCH_ERROR.lock().unwrap() = None;
}

pub fn spawn_prefetch(app: tauri::AppHandle, city_codes: Vec<String>) {
    let amap_key = app
        .state::<crate::state::AppState>()
        .effective_amap_key();
    if amap_key.trim().is_empty() {
        log_poi("skip", "prefetch skipped (amap key empty or unreachable)");
        return;
    }
    if daily_prefetch_has_enough(&app) {
        log_poi("skip", "daily pool has more than 10 spots, stop prefetch");
        return;
    }
    if PREFETCH_RUNNING.swap(true, Ordering::SeqCst) {
        log_poi("skip", "prefetch already-running");
        return;
    }

    clear_prefetch_error();
    log_poi("start", &format!("prefetch cities={}", city_codes.len()));
    tauri::async_runtime::spawn(async move {
        let started = Instant::now();
        'cities: for (index, code) in city_codes.iter().enumerate() {
            let mut city_attempts = 0u32;
            loop {
                if let Some(err) = last_prefetch_error() {
                    if is_fatal_amap_error(&err) {
                        eprintln!("[poi] prefetch aborted after fatal error: {err}");
                        break 'cities;
                    }
                }
                if daily_prefetch_has_enough(&app) {
                    log_poi("skip", "daily pool has more than 10 spots, stop prefetch");
                    break 'cities;
                }
                if city_has_prefetch_data(&app, code) {
                    log_poi(
                        "cached",
                        &format!(
                            "prefetch city {}/{} code={code} (already complete)",
                            index + 1,
                            city_codes.len()
                        ),
                    );
                    break;
                }
                city_attempts += 1;
                log_poi(
                    if city_attempts == 1 {
                        "network"
                    } else {
                        "retry"
                    },
                    &format!(
                        "prefetch city {}/{} code={code} attempt={city_attempts}",
                        index + 1,
                        city_codes.len()
                    ),
                );
                spawn_city_poi_fetch_with(app.clone(), code.clone(), false, false, true, None);
                while CITY_FETCH_RUNNING.lock().unwrap().contains(code) {
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                }
                if daily_prefetch_has_enough(&app) {
                    log_poi("skip", "daily pool has more than 10 spots, stop prefetch");
                    break 'cities;
                }
                if city_has_prefetch_data(&app, code) {
                    log_poi(
                        "cached",
                        &format!(
                            "prefetch city {}/{} code={code} fetch=complete",
                            index + 1,
                            city_codes.len()
                        ),
                    );
                    break;
                }
                log_poi(
                    "retry",
                    &format!("prefetch city {code} still incomplete, waiting to retry"),
                );
                tokio::time::sleep(std::time::Duration::from_millis(CITY_SWEEP_RETRY_DELAY_MS))
                    .await;
            }
        }
        eprintln!(
            "[poi] prefetch done cities={} elapsed={}ms",
            city_codes.len(),
            started.elapsed().as_millis()
        );
        PREFETCH_RUNNING.store(false, Ordering::SeqCst);
        if let Some(err) = last_prefetch_error() {
            let _ = app.emit("poi-prefetch-error", err);
        }
        let _ = app.emit("poi-prefetch-done", ());
    });
}

pub fn empty_amap_status() -> AmapStatus {
    AmapStatus {
        reachable: false,
        reason: Some("未填写高德 API Key".into()),
    }
}

pub fn amap_status_from_probe_body(body: &str) -> AmapStatus {
    let resp: AmapPlaceResponse = match serde_json::from_str(body) {
        Ok(resp) => resp,
        Err(_) => {
            return AmapStatus {
                reachable: false,
                reason: Some("高德返回无法解析".into()),
            };
        }
    };
    if resp.status == "1" {
        return AmapStatus {
            reachable: true,
            reason: None,
        };
    }
    let info = resp.info.unwrap_or_default();
    AmapStatus {
        reachable: false,
        reason: Some(amap_error_reason(&info)),
    }
}

pub fn amap_status_from_network_error(message: &str) -> AmapStatus {
    let raw = message.trim();
    let reason = if raw.contains("超时") {
        "高德请求失败: 请求超时"
    } else if raw.is_empty() {
        "高德请求失败: 网络错误"
    } else if raw.starts_with("高德请求失败") {
        raw
    } else {
        return AmapStatus {
            reachable: false,
            reason: Some(format!("高德请求失败: {raw}")),
        };
    };
    AmapStatus {
        reachable: false,
        reason: Some(reason.into()),
    }
}

async fn probe_amap_key(amap_key: &str) -> AmapStatus {
    let key = amap_key.trim();
    if key.is_empty() {
        return empty_amap_status();
    }
    let client = match Client::builder()
        .timeout(std::time::Duration::from_secs(AMAP_PROBE_TIMEOUT_SECS))
        .build()
    {
        Ok(client) => client,
        Err(err) => return amap_status_from_network_error(&err.to_string()),
    };
    let url = format!(
        "https://restapi.amap.com/v3/place/text?key={}&keywords={}&city=110000&citylimit=true&offset=1&page=1",
        urlencoding::encode(key),
        urlencoding::encode("公园"),
    );
    let mut last_status: Option<AmapStatus> = None;
    for attempt in 1..=AMAP_PROBE_QPS_ATTEMPTS {
        let body = match amap_get_text(&client, &url, &format!("probe attempt={attempt}")).await {
            Ok(body) => body,
            Err(err) => return amap_status_from_network_error(&err.to_string()),
        };
        let status = amap_status_from_probe_body(&body);
        if status.reachable {
            return status;
        }
        let info = status.reason.as_deref().unwrap_or("");
        if is_amap_qps_limit(info) && attempt < AMAP_PROBE_QPS_ATTEMPTS {
            last_status = Some(status);
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            continue;
        }
        return status;
    }
    last_status.unwrap_or_else(|| AmapStatus {
        reachable: false,
        reason: Some("高德服务暂不可用".into()),
    })
}

async fn probe_amap_key_singleflight(amap_key: &str) -> AmapStatus {
    let key = amap_key.trim().to_string();
    if key.is_empty() {
        return empty_amap_status();
    }
    let owned = key.clone();
    match singleflight(
        &AMAP_PROBE_FLIGHT,
        key.clone(),
        "probe key",
        || async move { Ok(probe_amap_key(&owned).await) },
    )
    .await
    {
        Ok(status) => status,
        Err(err) => amap_status_from_network_error(&err.to_string()),
    }
}

pub async fn ensure_amap_status(app: &AppHandle) -> Result<AmapStatus> {
    loop {
        let state = app.state::<crate::state::AppState>();
        let key = state.amap_key();
        if key.is_empty() {
            let status = empty_amap_status();
            state.store_amap_status("", status.clone());
            let _ = app.emit(AMAP_STATUS_EVENT, &status);
            return Ok(status);
        }
        if let Some(cached) = state.cached_amap_status(&key) {
            return Ok(cached);
        }
        let generation = state.amap_generation();
        let status = probe_amap_key_singleflight(&key).await;
        if !state.commit_amap_status(generation, &key, status.clone()) {
            continue;
        }
        let _ = app.emit(AMAP_STATUS_EVENT, &status);
        if status.reachable {
            let handle = app.clone();
            if let Err(err) = maybe_start_prefetch(handle) {
                eprintln!("[poi] prefetch after amap probe failed: {err:#}");
            }
        }
        return Ok(status);
    }
}

pub fn mark_amap_session_dead(app: &AppHandle, message: &str) {
    if !is_unrecoverable_amap_error(message) {
        return;
    }
    let state = app.state::<crate::state::AppState>();
    let key = state.amap_key();
    if key.is_empty() {
        return;
    }
    if let Some(existing) = state.cached_amap_status(&key) {
        if !existing.reachable {
            return;
        }
    }
    let reason = if let Some((_, info)) = message.split_once('（') {
        let info = info.trim_end_matches('）');
        amap_error_reason(info)
    } else if message.contains("超额") || message.contains("Key 无效") || message.contains("权限") {
        message
            .split_once(": ")
            .map(|(_, rest)| rest.trim().to_string())
            .filter(|rest| !rest.is_empty())
            .unwrap_or_else(|| message.to_string())
    } else {
        amap_error_reason(message)
    };
    let status = AmapStatus {
        reachable: false,
        reason: Some(reason),
    };
    state.store_amap_status(&key, status.clone());
    let _ = app.emit(AMAP_STATUS_EVENT, &status);
}

fn describe_amap_error(service: &str, info: &str) -> String {
    format!("{service}失败: {}", amap_error_reason(info))
}

fn amap_error_reason(info: &str) -> String {
    let raw = info.trim();
    if raw.is_empty() {
        return "未知错误".into();
    }
    let key = raw.to_ascii_uppercase().replace(' ', "_");
    let hint = match key.as_str() {
        "10003" | "10009" | "DAILY_QUERY_OVER_LIMIT" | "USER_DAILY_QUERY_OVER_LIMIT" => {
            "今日调用量已超额"
        }
        "10004" | "ACCESS_TOO_FREQUENT" => "调用过于频繁，请稍后再试",
        "10019"
        | "10020"
        | "10021"
        | "10026"
        | "10029"
        | "10044"
        | "CUQPS_HAS_EXCEEDED_THE_LIMIT"
        | "CQPS_HAS_EXCEEDED_THE_LIMIT" => "调用频率超限，请稍后再试",
        "10001" | "INVALID_USER_KEY" => "Key 无效，请确认填写的是 Web 服务 Key",
        "10013" | "INSUFFICIENT_PRIVILEGES" => "Key 权限不足，请在控制台开通「Web 服务」",
        "USER_KEY_RECYCLED" => "Key 已被回收",
        "USER_OVERDUE" => "账号已欠费或过期",
        "INVALID_USER_IP" => "当前 IP 不在白名单中",
        "INVALID_USER_DOMAIN" => "当前域名不在白名单中",
        "SERVICE_NOT_AVAILABLE" | "UNKNOWN_ERROR" => "高德服务暂不可用",
        _ => return raw.to_string(),
    };
    format!("{hint}（{raw}）")
}

fn is_fatal_amap_error(message: &str) -> bool {
    const NEEDLES: &[&str] = &[
        "DAILY_QUERY_OVER_LIMIT",
        "USER_DAILY_QUERY_OVER_LIMIT",
        "CUQPS_HAS_EXCEEDED_THE_LIMIT",
        "CQPS_HAS_EXCEEDED_THE_LIMIT",
        "ACCESS_TOO_FREQUENT",
        "INVALID_USER_KEY",
        "INSUFFICIENT_PRIVILEGES",
        "USER_KEY_RECYCLED",
        "USER_OVERDUE",
        "今日调用量已超额",
        "调用频率超限",
        "调用过于频繁",
        "Key 无效",
        "权限不足",
        "API Key 未配置",
    ];
    NEEDLES.iter().any(|needle| message.contains(needle))
}

#[derive(Debug, Deserialize)]
struct AmapDistrictResponse {
    status: String,
    info: Option<String>,
    districts: Option<Vec<AmapDistrict>>,
}

#[derive(Debug, Deserialize)]
struct AmapRegeoResponse {
    status: String,
    info: Option<String>,
    regeocode: Option<AmapRegeo>,
}

#[derive(Debug, Deserialize)]
struct AmapRegeo {
    #[serde(rename = "addressComponent")]
    address_component: Option<AmapAddressComponent>,
}

#[derive(Debug, Deserialize)]
struct AmapAddressComponent {
    #[serde(default, deserialize_with = "deserialize_flexible_string")]
    province: String,
    #[serde(default, deserialize_with = "deserialize_flexible_string")]
    city: String,
    #[serde(default, deserialize_with = "deserialize_flexible_string")]
    district: String,
    #[serde(default, deserialize_with = "deserialize_flexible_string")]
    township: String,
    #[serde(default, deserialize_with = "deserialize_flexible_string")]
    adcode: String,
}

#[derive(Debug, Deserialize)]
struct AmapIpResponse {
    status: String,
    info: Option<String>,
    #[serde(default, deserialize_with = "deserialize_flexible_string")]
    province: String,
}

#[derive(Debug, Deserialize)]
struct AmapDistrict {
    #[serde(default, deserialize_with = "deserialize_flexible_string")]
    name: String,
    #[serde(default, deserialize_with = "deserialize_flexible_string")]
    adcode: String,
    #[serde(default, deserialize_with = "deserialize_flexible_string")]
    center: String,
    #[serde(default, deserialize_with = "deserialize_flexible_string")]
    level: String,
    #[serde(default)]
    districts: Vec<AmapDistrict>,
}

#[derive(Debug, Deserialize)]
struct AmapPlaceResponse {
    status: String,
    info: Option<String>,
    pois: Option<Vec<AmapPoi>>,
}

#[derive(Debug, Deserialize)]
struct AmapPoi {
    id: String,
    name: String,
    location: String,
    #[serde(default, deserialize_with = "deserialize_flexible_string")]
    address: String,
    #[serde(default, deserialize_with = "deserialize_flexible_string")]
    adcode: String,
    #[serde(default, deserialize_with = "deserialize_flexible_string")]
    cityname: String,
    #[serde(
        default,
        rename = "type",
        deserialize_with = "deserialize_flexible_string"
    )]
    type_: String,
    #[serde(default, deserialize_with = "deserialize_flexible_string")]
    parent: String,
    #[serde(default, deserialize_with = "deserialize_flexible_string")]
    keytag: String,
    #[serde(default, deserialize_with = "deserialize_flexible_string")]
    tel: String,
    #[serde(default, deserialize_with = "deserialize_flexible_string")]
    website: String,
    #[serde(default, deserialize_with = "deserialize_flexible_string")]
    adname: String,
    #[serde(default, deserialize_with = "deserialize_biz_ext")]
    biz_ext: AmapBizExt,
    photos: Option<Vec<AmapPhoto>>,
}

#[derive(Debug, Default, Deserialize)]
struct AmapBizExt {
    #[serde(default, deserialize_with = "deserialize_flexible_string")]
    rating: String,
    #[serde(default, deserialize_with = "deserialize_flexible_string")]
    opentime2: String,
    #[serde(default, deserialize_with = "deserialize_flexible_string")]
    open_time: String,
    #[serde(default, deserialize_with = "deserialize_flexible_string")]
    level: String,
}

#[derive(Debug, Deserialize)]
struct AmapPhoto {
    url: String,
}

fn deserialize_flexible_string<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    match value {
        serde_json::Value::String(s) => Ok(s),
        serde_json::Value::Array(items) => Ok(items
            .iter()
            .filter_map(|item| item.as_str())
            .collect::<Vec<_>>()
            .join(";")),
        serde_json::Value::Null => Ok(String::new()),
        other => Ok(other.to_string()),
    }
}

fn deserialize_biz_ext<'de, D>(deserializer: D) -> Result<AmapBizExt, D::Error>
where
    D: Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    match value {
        serde_json::Value::Object(_) => {
            serde_json::from_value(value).map_err(serde::de::Error::custom)
        }
        _ => Ok(AmapBizExt::default()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo(url: &str) -> AmapPhoto {
        AmapPhoto { url: url.into() }
    }

    #[test]
    fn pick_best_cover_url_prefers_type_pic_over_thumbnail() {
        let photos = vec![
            photo("http://store.is.autonavi.com/showpic/833683653da28ba0fc3b622708a29123"),
            photo("http://store.is.autonavi.com/showpic/5471372d7d5ac6c6e09a441e8f6dcf01"),
            photo(
                "https://store.is.autonavi.com/showpic/21390eea6ca392e70000002739378659?type=pic",
            ),
        ];
        assert_eq!(
            pick_best_cover_url(Some(&photos)),
            "https://store.is.autonavi.com/showpic/21390eea6ca392e70000002739378659?type=pic"
        );
    }

    #[test]
    fn pick_best_cover_url_prefers_aos_comment_high_res() {
        let photos = vec![
            photo("http://store.is.autonavi.com/showpic/833683653da28ba0fc3b622708a29123"),
            photo("https://aos-comment.amap.com/B01FE18UEJ/comment/6baaec580ec7a96a37ec189da41ff77d_2048_2048_80.jpg"),
            photo("https://store.is.autonavi.com/showpic/21390eea6ca392e70000002739378659?type=pic"),
        ];
        assert_eq!(
            pick_best_cover_url(Some(&photos)),
            "https://aos-comment.amap.com/B01FE18UEJ/comment/6baaec580ec7a96a37ec189da41ff77d_2048_2048_80.jpg"
        );
    }

    #[test]
    fn pick_best_cover_url_returns_one_when_scores_tie() {
        let photos = vec![
            photo("http://example.com/a.jpg"),
            photo("http://example.com/b.jpg"),
        ];
        let picked = pick_best_cover_url(Some(&photos));
        assert!(picked == "https://example.com/a.jpg" || picked == "https://example.com/b.jpg");
    }

    #[test]
    fn pick_best_cover_url_empty_photos() {
        assert_eq!(pick_best_cover_url(None), "");
        assert_eq!(pick_best_cover_url(Some(&[])), "");
    }

    #[test]
    fn normalize_cover_url_upgrades_showpic_thumbnail() {
        assert_eq!(
            normalize_cover_url(
                "http://store.is.autonavi.com/showpic/833683653da28ba0fc3b622708a29123"
            ),
            "https://store.is.autonavi.com/showpic/833683653da28ba0fc3b622708a29123?type=pic"
        );
    }

    #[test]
    fn merge_cover_url_keeps_existing_when_incoming_empty() {
        let existing = "https://store.is.autonavi.com/showpic/abc?type=pic";
        assert_eq!(merge_cover_url(existing, ""), existing);
    }

    #[test]
    fn merge_cover_url_fills_empty_existing() {
        assert_eq!(
            merge_cover_url("", "http://store.is.autonavi.com/showpic/abc"),
            "https://store.is.autonavi.com/showpic/abc?type=pic"
        );
    }

    #[test]
    fn normalize_cover_url_leaves_type_pic_unchanged() {
        let url = "https://store.is.autonavi.com/showpic/21390eea6ca392e70000002739378659?type=pic";
        assert_eq!(normalize_cover_url(url), url);
    }

    #[test]
    fn normalize_cover_url_leaves_aos_comment_unchanged() {
        let url = "https://aos-comment.amap.com/B01FE18UEJ/comment/6baaec580ec7a96a37ec189da41ff77d_2048_2048_80.jpg";
        assert_eq!(normalize_cover_url(url), url);
    }

    #[test]
    fn collect_county_districts_keeps_qu_xian_and_county_city() {
        let json = r#"{
          "status": "1",
          "districts": [{
            "name": "石家庄市",
            "adcode": "130100",
            "center": "114.514793,38.042228",
            "level": "city",
            "districts": [
              { "name": "长安区", "adcode": "130102", "center": "114.5393,38.0368", "level": "district" },
              { "name": "井陉县", "adcode": "130121", "center": "114.1452,38.0322", "level": "district" },
              { "name": "辛集市", "adcode": "130181", "center": "115.2176,37.9431", "level": "district" },
              { "name": "市辖区", "adcode": "130101", "center": "114.514793,38.042228", "level": "district" }
            ]
          }]
        }"#;
        let resp: AmapDistrictResponse = serde_json::from_str(json).unwrap();
        let list = collect_county_districts(&resp.districts.unwrap_or_default(), "130100");
        let names: Vec<&str> = list.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, vec!["长安区", "井陉县", "辛集市"]);
    }

    #[test]
    fn parse_regeo_and_ip_province() {
        let regeo: AmapRegeoResponse = serde_json::from_str(
            r#"{
              "status": "1",
              "regeocode": {
                "addressComponent": { "province": "江苏省", "city": "南京市" }
              }
            }"#,
        )
        .unwrap();
        assert_eq!(
            regeo.regeocode.unwrap().address_component.unwrap().province,
            "江苏省"
        );

        let ip: AmapIpResponse = serde_json::from_str(
            r#"{ "status": "1", "info": "OK", "province": "北京市", "city": "北京市" }"#,
        )
        .unwrap();
        assert_eq!(ip.province, "北京市");

        let ip_empty: AmapIpResponse =
            serde_json::from_str(r#"{ "status": "1", "province": [] }"#).unwrap();
        assert!(ip_empty.province.is_empty());
    }

    #[test]
    fn is_county_level_skips_city_and_street() {
        assert!(is_county_level("district", "东城区"));
        assert!(is_county_level("district", "克什克腾旗"));
        assert!(!is_county_level("city", "石家庄市"));
        assert!(!is_county_level("street", "朝阳门街道"));
        assert!(!is_county_level("district", "市辖区"));
    }

    #[test]
    fn sanitize_drops_municipality_as_district() {
        let list = vec![
            DistrictRef {
                code: "110000".into(),
                name: "北京市".into(),
                center: [116.4, 39.9],
            },
            DistrictRef {
                code: "110100".into(),
                name: "北京市".into(),
                center: [116.4, 39.9],
            },
            DistrictRef {
                code: "110105".into(),
                name: "朝阳区".into(),
                center: [116.4, 39.9],
            },
            DistrictRef {
                code: "110108".into(),
                name: "海淀区".into(),
                center: [116.3, 39.9],
            },
        ];
        let clean = sanitize_city_districts(&list, "110100");
        assert_eq!(
            clean.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(),
            vec!["朝阳区", "海淀区"]
        );
        assert!(usable_district_adcode("320500", "320583", "昆山市"));
        assert!(!usable_district_adcode("110100", "110000", "北京市"));
    }

    #[test]
    fn collect_streets_keeps_api_street_names() {
        let json = r#"{
          "status": "1",
          "districts": [{
            "name": "福田区",
            "adcode": "440304",
            "center": "114.055,22.541",
            "level": "district",
            "districts": [
              { "name": "园岭街道", "adcode": "440304", "center": "114.085,22.557", "level": "street" },
              { "name": "沙头街道", "adcode": "440304", "center": "114.048,22.525", "level": "street" },
              { "name": "梅林街道", "adcode": "440304", "center": "114.049,22.571", "level": "street" }
            ]
          }]
        }"#;
        let resp: AmapDistrictResponse = serde_json::from_str(json).unwrap();
        let streets = collect_streets(&resp.districts.unwrap());
        let names: Vec<&str> = streets.iter().map(|item| item.name.as_str()).collect();
        assert_eq!(names, vec!["园岭街道", "沙头街道", "梅林街道"]);
    }

    #[test]
    fn is_amap_qps_limit_detects_concurrent_cap() {
        assert!(is_amap_qps_limit("CUQPS_HAS_EXCEEDED_THE_LIMIT"));
        assert!(is_amap_qps_limit("CQPS_HAS_EXCEEDED_THE_LIMIT"));
        assert!(!is_amap_qps_limit("INVALID_USER_KEY"));
        assert!(!is_amap_qps_limit("USER_DAILY_QUERY_OVER_LIMIT"));
    }

    #[test]
    fn amap_search_adcode_maps_municipalities() {
        assert_eq!(amap_search_adcode("110100"), "110000");
        assert_eq!(amap_search_adcode("500100"), "500000");
        assert_eq!(amap_search_adcode("510100"), "510100");
    }

    #[test]
    fn adcode_in_city_keeps_local_and_drops_outsiders() {
        assert!(adcode_in_city("110108", "110100"));
        assert!(adcode_in_city("110119", "110100"));
        assert!(!adcode_in_city("360681", "110100"));
        assert!(adcode_in_city("510104", "510100"));
        assert!(!adcode_in_city("510300", "510100"));
        assert!(adcode_in_city("500237", "500100"));
        assert!(!adcode_in_city("130102", "110100"));
    }

    #[test]
    fn amap_poi_in_city_uses_cityname_when_adcode_missing() {
        let beijing = AmapPoi {
            id: "1".into(),
            name: "香山".into(),
            location: "116.1,39.9".into(),
            address: String::new(),
            adcode: String::new(),
            cityname: "北京市".into(),
            type_: String::new(),
            parent: String::new(),
            keytag: String::new(),
            tel: String::new(),
            website: String::new(),
            adname: String::new(),
            biz_ext: AmapBizExt::default(),
            photos: None,
        };
        let guixi = AmapPoi {
            id: "2".into(),
            name: "龙虎山".into(),
            location: "117.0,28.1".into(),
            address: "贵溪市".into(),
            adcode: "360681".into(),
            cityname: "鹰潭市".into(),
            type_: String::new(),
            parent: String::new(),
            keytag: String::new(),
            tel: String::new(),
            website: String::new(),
            adname: String::new(),
            biz_ext: AmapBizExt::default(),
            photos: None,
        };
        assert!(amap_poi_in_city(&beijing, "110100", "北京市"));
        assert!(!amap_poi_in_city(&guixi, "110100", "北京市"));
    }

    fn sample_amap_poi(adcode: &str, name: &str, address: &str) -> AmapPoi {
        AmapPoi {
            id: name.into(),
            name: name.into(),
            location: "120.9,31.3".into(),
            address: address.into(),
            adcode: adcode.into(),
            cityname: "苏州市".into(),
            type_: "风景名胜".into(),
            parent: String::new(),
            keytag: String::new(),
            tel: String::new(),
            website: String::new(),
            adname: String::new(),
            biz_ext: AmapBizExt::default(),
            photos: None,
        }
    }

    #[test]
    fn amap_poi_in_search_area_keeps_matching_district() {
        let zhouzhuang = sample_amap_poi("320583", "周庄古镇", "昆山市周庄镇");
        assert!(amap_poi_in_search_area(
            &zhouzhuang,
            "320583",
            "昆山市",
            "320500",
            "苏州市"
        ));
        let wuzhong = sample_amap_poi("320506", "上方山", "吴中区");
        assert!(!amap_poi_in_search_area(
            &wuzhong,
            "320583",
            "昆山市",
            "320500",
            "苏州市"
        ));
    }

    #[test]
    fn amap_poi_in_search_area_city_fallback_keeps_citywide() {
        let poi = sample_amap_poi("320506", "上方山", "吴中区");
        assert!(amap_poi_in_search_area(
            &poi,
            "320500",
            "",
            "320500",
            "苏州市"
        ));
    }

    #[test]
    fn poi_search_units_uses_districts_when_present() {
        let districts = vec![DistrictRef {
            code: "320583".into(),
            name: "昆山市".into(),
            center: [120.98, 31.38],
        }];
        let units = poi_search_units("320500", &districts);
        assert_eq!(units.len(), 1);
        assert_eq!(units[0].code, "320583");
        assert_eq!(search_adcode_for_unit("320500", &units[0]), "320583");
    }

    #[test]
    fn poi_search_units_falls_back_to_city() {
        let units = poi_search_units("110100", &[]);
        assert_eq!(units.len(), 1);
        assert_eq!(units[0].code, "110100");
        assert_eq!(search_adcode_for_unit("110100", &units[0]), "110000");
    }

    #[test]
    fn district_focus_skips_other_districts_in_same_city() {
        let wanted = WantedPoiScope {
            city_code: "320500".into(),
            district_code: Some("320583".into()),
        };
        assert!(district_is_unwanted(Some(&wanted), "320500", "320506"));
        assert!(!district_is_unwanted(Some(&wanted), "320500", "320583"));
        let city_wide = WantedPoiScope {
            city_code: "320500".into(),
            district_code: None,
        };
        assert!(!district_is_unwanted(Some(&city_wide), "320500", "320506"));
    }

    #[test]
    fn city_poi_caches_complete_requires_current_format() {
        let root = std::env::temp_dir().join(format!(
            "mounting-poi-cache-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        assert!(!city_poi_caches_complete(&root, "320500"));
        write_city_poi_format(&root, "320500", 2).unwrap();
        assert!(!city_poi_caches_complete(&root, "320500"));
        write_city_poi_format(&root, "320500", POI_CACHE_FORMAT).unwrap();
        assert!(city_poi_caches_complete(&root, "320500"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn district_pois_file_alone_does_not_count_as_fetched() {
        let root = std::env::temp_dir().join(format!(
            "mounting-poi-district-dump-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        write_district_pois_cache(
            &root,
            "320583",
            &[named_poi("B0FFFYOXEB", "花桥中央公园", 121.1, 31.3, "")],
        )
        .unwrap();
        let streets = vec![DistrictRef {
            code: "花桥镇".into(),
            name: "花桥镇".into(),
            center: [121.11, 31.28],
        }];
        write_district_streets_cache(&root, "320583", &streets).unwrap();
        assert!(
            !district_poi_fetch_complete(&root, "320500", "320583"),
            "partial/leftover pois.json must not skip remaining streets"
        );

        let mut progress = CityPoiProgress::default();
        for keyword in POI_KEYWORDS {
            progress.mark_done("320583", "花桥镇", keyword);
        }
        write_city_poi_progress(&root, "320500", &progress).unwrap();
        assert!(district_poi_fetch_complete(&root, "320500", "320583"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn incomplete_city_is_not_treated_as_cached() {
        let root = std::env::temp_dir().join(format!(
            "mounting-poi-incomplete-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        assert!(!city_poi_caches_complete(&root, "320500"));
        write_city_poi_format(&root, "320500", POI_CACHE_FORMAT - 1).unwrap();
        assert!(
            !city_poi_caches_complete(&root, "320500"),
            "old format must not skip prefetch even if the city already has POIs in the DB"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn street_search_keyword_prefixes_street_name() {
        assert_eq!(
            street_search_keyword("周庄镇", "风景名胜"),
            "周庄镇 风景名胜"
        );
        assert_eq!(street_search_keyword("", "风景名胜"), "风景名胜");
        assert_eq!(street_search_keyword("  ", "森林公园"), "森林公园");
        assert_eq!(
            amap_types_for_keyword("公园"),
            Some("110100|110101|110103|110105")
        );
        assert_eq!(amap_types_for_keyword("风景名胜"), Some("110000"));
        assert_eq!(amap_types_for_keyword("山峰"), Some("190401"));
        assert_eq!(amap_types_for_keyword("湖泊"), Some("190405"));
        assert_eq!(
            search_query_for_keyword("花桥镇", "公园"),
            ("公园".into(), Some("110100|110101|110103|110105"))
        );
        assert_eq!(
            search_query_for_keyword("花桥镇", "风景名胜"),
            ("风景名胜".into(), Some("110000"))
        );
        assert_eq!(
            search_query_for_keyword("", "公园"),
            ("公园".into(), Some("110100|110101|110103|110105"))
        );
        assert_eq!(valid_search_center([0.0, 0.0]), None);
        assert_eq!(valid_search_center([121.07, 31.32]), Some([121.07, 31.32]));
    }

    #[test]
    fn street_search_units_falls_back_to_district_when_empty() {
        let district = DistrictRef {
            code: "320583".into(),
            name: "昆山市".into(),
            center: [120.98, 31.38],
        };
        let units = street_search_units(&district, &[]);
        assert_eq!(units.len(), 1);
        assert_eq!(units[0].code, "320583");
        assert_eq!(units[0].name, "昆山市");
    }

    #[test]
    fn street_search_units_keeps_streets_when_present() {
        let district = DistrictRef {
            code: "320583".into(),
            name: "昆山市".into(),
            center: [120.98, 31.38],
        };
        let streets = vec![DistrictRef {
            code: "周庄镇".into(),
            name: "周庄镇".into(),
            center: [120.85, 31.12],
        }];
        let units = street_search_units(&district, &streets);
        assert_eq!(units.len(), 1);
        assert_eq!(units[0].name, "周庄镇");
    }

    #[test]
    fn progress_skips_finished_keyword_only() {
        let mut progress = CityPoiProgress::default();
        assert!(!progress.is_done("320583", "周庄镇", "风景名胜"));
        progress.mark_done("320583", "周庄镇", "风景名胜");
        assert!(progress.is_done("320583", "周庄镇", "风景名胜"));
        assert!(!progress.is_done("320583", "周庄镇", "森林公园"));
        assert!(!progress.is_done("320583", "锦溪镇", "风景名胜"));
        let pending: Vec<&str> = POI_KEYWORDS
            .iter()
            .copied()
            .filter(|keyword| !progress.is_done("320583", "周庄镇", keyword))
            .collect();
        assert_eq!(pending[0], "公园");
        assert_eq!(pending.len(), POI_KEYWORDS.len() - 1);
    }

    #[test]
    fn unfinished_keyword_is_retried_next_pass() {
        let mut progress = CityPoiProgress::default();
        progress.mark_done("320506", "光福镇", "森林公园");
        let pending = pending_keywords(&progress, "320506", "光福镇");
        assert!(pending.contains(&"自然风景"));
        assert!(!pending.contains(&"森林公园"));
        assert!(!progress.is_done("320506", "光福镇", "自然风景"));
        assert_eq!(pending.len(), POI_KEYWORDS.len() - 1);
    }

    #[test]
    fn keyword_log_kind_marks_resume_and_retries() {
        assert_eq!(keyword_log_kind(false, 1, 0), "network");
        assert_eq!(keyword_log_kind(true, 1, 0), "retry");
        assert_eq!(keyword_log_kind(false, 1, 1), "retry");
        assert_eq!(keyword_log_kind(false, 2, 0), "retry");
    }

    #[test]
    fn progress_roundtrip_keeps_done_keywords() {
        let root = std::env::temp_dir().join(format!(
            "mounting-poi-progress-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let mut progress = CityPoiProgress::default();
        progress.mark_done("320583", "周庄镇", "风景名胜");
        write_city_poi_progress(&root, "320500", &progress).unwrap();
        let loaded = read_city_poi_progress(&root, "320500").unwrap();
        assert!(loaded.is_done("320583", "周庄镇", "风景名胜"));
        assert!(!loaded.is_done("320583", "周庄镇", "森林公园"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn all_street_keywords_done_requires_every_keyword() {
        let district = DistrictRef {
            code: "320583".into(),
            name: "昆山市".into(),
            center: [120.98, 31.38],
        };
        let streets = vec![DistrictRef {
            code: "周庄镇".into(),
            name: "周庄镇".into(),
            center: [120.85, 31.12],
        }];
        let mut progress = CityPoiProgress::default();
        assert!(!all_street_keywords_done(&progress, &district, &streets));
        for keyword in POI_KEYWORDS {
            progress.mark_done("320583", "周庄镇", keyword);
        }
        assert!(all_street_keywords_done(&progress, &district, &streets));
    }

    #[test]
    fn debug_abort_only_when_cached_and_keyword_done_every_20() {
        assert!(!should_debug_abort(true, 20, true, false));
        assert!(!should_debug_abort(true, 19, true, true));
        assert!(!should_debug_abort(true, 20, false, true));
        assert!(!should_debug_abort(false, 20, true, true));
        assert!(should_debug_abort(true, 20, true, true));
        assert!(should_debug_abort(true, 40, true, true));
        let poi = named_poi("B001", "周庄古镇", 120.85, 31.12, "");
        let msg = debug_abort_message(&poi, "320583", "周庄镇", "风景名胜");
        assert!(msg.contains("poi_id=B001"));
        assert!(msg.contains("street=周庄镇"));
        assert!(msg.contains("keyword=风景名胜"));
        assert!(msg.contains("already done"));
    }

    #[test]
    fn scenic_level_label_prefers_keytag_and_amap_level() {
        assert_eq!(scenic_level_label("5A景区", ""), "5A景区");
        assert_eq!(scenic_level_label("景区", "AAAAA"), "5A景区");
        assert_eq!(scenic_level_label("自然风光", ""), "");
        assert_eq!(scenic_level_label("4A景区", "AAA"), "4A景区");
    }

    #[test]
    fn secondary_poi_name_drops_parent_child_places() {
        assert!(is_secondary_poi_name("故宫博物院-北门"));
        assert!(is_secondary_poi_name("故宫博物院-皇极殿"));
        assert!(is_secondary_poi_name("故宫博物院—慈宁宫"));
        assert!(!is_secondary_poi_name("故宫博物院"));
        assert!(!is_secondary_poi_name("北海公园"));
        assert!(!is_secondary_poi_name("-北门"));
    }

    #[test]
    fn village_committee_is_not_a_nature_spot() {
        assert!(is_non_nature_text(
            "昆山市周市镇新镇村村民委员会",
            "风景名胜;风景名胜"
        ));
        assert!(is_non_nature_text(
            "周市镇新镇社区",
            "政府机构及社会团体;乡镇以下级政府及事业单位;村民委员会"
        ));
        assert!(!is_non_nature_text("周庄古镇", "风景名胜;风景名胜"));
        assert!(!is_non_nature_text("阳澄湖", "风景名胜;湖泊"));
        assert!(is_non_nature_text("新城香悦花园", "风景名胜;风景名胜"));
        assert!(is_non_nature_text(
            "万科金色家园",
            "商务住宅;住宅区;住宅小区"
        ));
        assert!(!is_non_nature_text("云台花园公园", "风景名胜;公园"));
        assert!(is_non_nature_text(
            "上海中油白鹤石油燃气有限公司",
            "风景名胜;风景名胜"
        ));
        assert!(is_non_nature_text(
            "枫渡酒店(花溪公园花桥地铁站店)",
            "风景名胜;公园广场;公园"
        ));
        assert!(is_non_nature_text("心悦广告", "风景名胜"));
        assert!(!is_non_nature_text("荷花池", "风景名胜;湖泊"));
        assert!(is_non_nature_text("阳澄湖大闸蟹", "风景名胜;风景名胜"));
        assert!(!is_non_nature_text("阳澄湖", "风景名胜;湖泊"));
        assert!(!is_non_nature_text(
            "花桥中央公园",
            "体育休闲服务;公园广场;公园"
        ));
        assert!(is_non_nature_text("花桥", "地名地址信息;热点地名;热点地名"));
        assert!(is_non_nature_text("千灯服务区", "风景名胜;风景名胜"));
        assert!(is_non_nature_text(
            "陆家镇陆家社区碧湖苑地上停车场",
            "交通设施服务;停车场;公共停车场"
        ));
        assert!(is_non_nature_text(
            "上海前纪叉车培训(陆家镇店)",
            "科教文化服务;培训机构;培训机构"
        ));
        assert!(is_non_nature_text(
            "跨越速运昆山陆家分拨(普洛斯物流园)",
            "公司企业;公司;物流仓储"
        ));
        assert!(!is_non_nature_text("花溪公园", "风景名胜;公园广场;公园"));

        let mut junk = named_poi("xinzhen", "昆山市周市镇新镇村村民委员会", 120.98, 31.47, "");
        junk.types = "风景名胜".into();
        let kept = filter_primary_pois(vec![
            named_poi("zhouzhuang", "周庄古镇", 120.85, 31.12, ""),
            junk,
        ]);
        assert_eq!(
            kept.iter()
                .map(|poi| poi.poi_id.as_str())
                .collect::<Vec<_>>(),
            vec!["zhouzhuang"]
        );
    }

    fn sample_poi(lng: f64, lat: f64) -> PoiRecord {
        PoiRecord {
            poi_id: format!("{lng},{lat}"),
            name: "景点".into(),
            city_code: "320100".into(),
            city_name: "南京市".into(),
            province_name: "江苏省".into(),
            latitude: lat,
            longitude: lng,
            address: String::new(),
            types: String::new(),
            cover_url: String::new(),
            parent_id: String::new(),
            scenic_level: String::new(),
            rating: String::new(),
            open_time: String::new(),
            tel: String::new(),
            website: String::new(),
            district_code: String::new(),
            district_name: String::new(),
            favorited: false,
            visited: false,
            spot_id: None,
        }
    }

    fn named_poi(id: &str, name: &str, lng: f64, lat: f64, parent_id: &str) -> PoiRecord {
        let mut poi = sample_poi(lng, lat);
        poi.poi_id = id.into();
        poi.name = name.into();
        poi.parent_id = parent_id.into();
        poi
    }

    #[test]
    fn explore_hides_child_when_parent_is_in_list() {
        let parent = named_poi("huqiu", "虎丘山风景区", 120.62, 31.33, "");
        let child = named_poi("pagoda", "虎丘塔", 120.62, 31.33, "huqiu");
        let kept = filter_explore_subsidiaries(vec![parent.clone(), child]);
        assert_eq!(
            kept.iter()
                .map(|poi| poi.poi_id.as_str())
                .collect::<Vec<_>>(),
            vec!["huqiu"]
        );
    }

    #[test]
    fn explore_keeps_spot_when_amap_parent_is_missing_from_list() {
        let zhuozheng = named_poi("zhuozheng", "拙政园", 120.63, 31.32, "suzhou-gardens");
        let kept = filter_explore_subsidiaries(vec![zhuozheng.clone()]);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].poi_id, "zhuozheng");
    }

    #[test]
    fn explore_hides_nearby_name_prefix_child() {
        let parent = named_poi("tiantan", "天坛公园", 116.41, 39.88, "");
        let child = named_poi("huahai", "天坛公园花海", 116.412, 39.881, "");
        let kept = filter_explore_subsidiaries(vec![parent.clone(), child]);
        assert_eq!(
            kept.iter()
                .map(|poi| poi.poi_id.as_str())
                .collect::<Vec<_>>(),
            vec!["tiantan"]
        );
    }

    #[test]
    fn explore_keeps_far_name_prefix_match() {
        let parent = named_poi("tiantan", "天坛公园", 116.41, 39.88, "");
        let child = named_poi("huahai", "天坛公园花海", 116.50, 39.88, "");
        let kept = filter_explore_subsidiaries(vec![parent, child.clone()]);
        assert!(kept.iter().any(|poi| poi.poi_id == "huahai"));
    }

    #[test]
    fn explore_ignores_one_character_name_prefix() {
        let flower = named_poi("hua", "花", 120.1, 30.2, "");
        let other = named_poi("huahai", "花海", 120.101, 30.2, "");
        let kept = filter_explore_subsidiaries(vec![flower, other]);
        assert_eq!(kept.len(), 2);
    }

    #[test]
    fn explore_keeps_park_when_short_place_name_shares_prefix() {
        let place = named_poi("huaqiao-place", "花桥", 121.106, 31.303, "");
        let park = named_poi("central", "花桥中央公园", 121.116, 31.292, "");
        let kept = filter_explore_subsidiaries(vec![place, park]);
        assert!(kept.iter().any(|poi| poi.poi_id == "central"));
    }

    #[test]
    fn median_poi_center_ignores_outliers() {
        let pois = vec![
            sample_poi(118.7, 32.0),
            sample_poi(118.8, 32.05),
            sample_poi(118.9, 32.1),
            sample_poi(116.4, 39.9),
        ];
        let center = median_poi_center(&pois).unwrap();
        assert!((center[0] - 118.8).abs() < 0.15);
        assert!((center[1] - 32.05).abs() < 0.15);
    }

    #[test]
    fn median_poi_center_empty() {
        assert_eq!(median_poi_center(&[]), None);
    }

    #[test]
    fn amap_error_reason_explains_quota() {
        assert!(amap_error_reason("USER_DAILY_QUERY_OVER_LIMIT").contains("超额"));
        assert!(amap_error_reason("CUQPS_HAS_EXCEEDED_THE_LIMIT").contains("超限"));
        assert!(
            describe_amap_error("高德 POI 请求", "DAILY_QUERY_OVER_LIMIT")
                .contains("高德 POI 请求失败")
        );
    }

    #[test]
    fn amap_error_reason_keeps_unknown_code() {
        assert_eq!(amap_error_reason("SOME_NEW_CODE"), "SOME_NEW_CODE");
    }

    #[test]
    fn probe_status_empty_key_is_unreachable() {
        let status = empty_amap_status();
        assert!(!status.reachable);
        assert!(status.reason.unwrap().contains("未填写"));
    }

    #[test]
    fn probe_status_ok_body_is_reachable() {
        let status = amap_status_from_probe_body(
            r#"{ "status": "1", "info": "OK", "pois": [{ "id": "1", "name": "公园", "location": "116.4,39.9" }] }"#,
        );
        assert!(status.reachable);
        assert!(status.reason.is_none());
    }

    #[test]
    fn probe_status_quota_is_unreachable() {
        let status = amap_status_from_probe_body(
            r#"{ "status": "0", "info": "DAILY_QUERY_OVER_LIMIT", "infocode": "10003" }"#,
        );
        assert!(!status.reachable);
        assert!(status.reason.unwrap().contains("超额"));
    }

    #[test]
    fn probe_status_invalid_key_is_unreachable() {
        let status = amap_status_from_probe_body(
            r#"{ "status": "0", "info": "INVALID_USER_KEY", "infocode": "10001" }"#,
        );
        assert!(!status.reachable);
        assert!(status.reason.unwrap().contains("Key 无效"));
    }

    #[test]
    fn probe_status_invalid_json_is_unreachable() {
        let status = amap_status_from_probe_body("not-json");
        assert!(!status.reachable);
        assert!(status.reason.unwrap().contains("无法解析"));
    }

    #[test]
    fn probe_status_timeout_is_unreachable() {
        let status = amap_status_from_network_error("高德请求失败: 请求超时");
        assert!(!status.reachable);
        assert!(status.reason.unwrap().contains("超时"));
    }

    #[test]
    fn quota_and_invalid_key_are_fatal() {
        assert!(is_fatal_amap_error(
            "高德 POI 请求失败: 今日调用量已超额（USER_DAILY_QUERY_OVER_LIMIT）"
        ));
        assert!(is_fatal_amap_error(
            "高德 POI 请求失败: Key 无效，请确认填写的是 Web 服务 Key"
        ));
        assert!(!is_fatal_amap_error("未找到该城市的自然景点 POI"));
    }

    #[test]
    fn qps_is_recoverable_daily_quota_is_not() {
        assert!(!is_unrecoverable_amap_error(
            "高德 POI 请求失败: 调用频率超限，请稍后再试（CUQPS_HAS_EXCEEDED_THE_LIMIT）"
        ));
        assert!(!is_unrecoverable_amap_error("请求超时"));
        assert!(is_unrecoverable_amap_error(
            "高德 POI 请求失败: 今日调用量已超额（USER_DAILY_QUERY_OVER_LIMIT）"
        ));
        assert!(is_unrecoverable_amap_error(
            "高德 POI 请求失败: Key 无效，请确认填写的是 Web 服务 Key"
        ));
    }

    fn sample_regions() -> Regions {
        Regions::from_test_data(crate::models::RegionsData {
            version: "test".into(),
            provinces: vec![
                crate::models::ProvinceRef {
                    code: "110000".into(),
                    name: "北京市".into(),
                    cities: vec![crate::models::CityRef {
                        code: "110100".into(),
                        name: "北京市".into(),
                    }],
                },
                crate::models::ProvinceRef {
                    code: "440000".into(),
                    name: "广东省".into(),
                    cities: vec![crate::models::CityRef {
                        code: "440300".into(),
                        name: "深圳市".into(),
                    }],
                },
            ],
        })
    }

    #[test]
    fn location_from_regeo_maps_municipality_district() {
        let json = r#"{
          "status": "1",
          "regeocode": {
            "addressComponent": {
              "province": "北京市",
              "city": [],
              "district": "海淀区",
              "adcode": "110108"
            }
          }
        }"#;
        let resolved = location_from_regeo(&sample_regions(), json).unwrap();
        assert_eq!(resolved.city_code, "110100");
        assert_eq!(resolved.district_code, "110108");
        assert_eq!(resolved.district_name, "海淀区");
    }

    #[test]
    fn location_from_regeo_maps_prefecture_district() {
        let json = r#"{
          "status": "1",
          "regeocode": {
            "addressComponent": {
              "province": "广东省",
              "city": "深圳市",
              "district": "福田区",
              "adcode": "440304"
            }
          }
        }"#;
        let resolved = location_from_regeo(&sample_regions(), json).unwrap();
        assert_eq!(resolved.province_name, "广东省");
        assert_eq!(resolved.city_code, "440300");
        assert_eq!(resolved.city_name, "深圳市");
        assert_eq!(resolved.district_code, "440304");
        assert_eq!(resolved.district_name, "福田区");
        assert_eq!(resolved.street_name, "");
    }

    #[test]
    fn location_from_regeo_reads_township() {
        let json = r#"{
          "status": "1",
          "regeocode": {
            "addressComponent": {
              "province": "广东省",
              "city": "深圳市",
              "district": "福田区",
              "township": "园岭街道",
              "adcode": "440304"
            }
          }
        }"#;
        let resolved = location_from_regeo(&sample_regions(), json).unwrap();
        assert_eq!(resolved.district_code, "440304");
        assert_eq!(resolved.district_name, "福田区");
        assert_eq!(resolved.street_name, "园岭街道");
    }

    #[test]
    fn regeo_cache_key_rounds_to_four_decimals() {
        assert_eq!(regeo_cache_key(116.397428, 39.90923), "116.3974,39.9092");
        assert_eq!(
            regeo_cache_key(116.397428, 39.90923),
            regeo_cache_key(116.397449, 39.90923)
        );
        assert_ne!(
            regeo_cache_key(116.3974, 39.9092),
            regeo_cache_key(116.3984, 39.9092)
        );
    }

    #[test]
    fn empty_admin_cache_is_a_hit() {
        let root = std::env::temp_dir().join(format!(
            "mounting-empty-admin-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        write_city_districts_cache(&root, "320500", &[]).unwrap();
        write_district_streets_cache(&root, "320583", &[]).unwrap();
        assert_eq!(read_city_districts_cache(&root, "320500").unwrap().len(), 0);
        assert_eq!(
            read_district_streets_cache(&root, "320583").unwrap().len(),
            0
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn load_city_districts_without_key_returns_empty() {
        let root = std::env::temp_dir().join(format!(
            "mounting-no-key-districts-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let list = load_city_districts(&root, "", "320500").await.unwrap();
        assert!(list.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn load_city_center_without_key_uses_pois() {
        let root = std::env::temp_dir().join(format!(
            "mounting-no-key-center-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let center = load_city_center(&root, "", "320500", Some([120.98, 31.38]))
            .await
            .unwrap();
        assert_eq!(center, [120.98, 31.38]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
