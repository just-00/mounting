use crate::daily::{resolve_city_codes, try_lock_after_poi_fetch};
use crate::models::{DistrictRef, PoiRecord};
use crate::regions::Regions;
use anyhow::Result;
use reqwest::Client;
use serde::Deserialize;
use serde::de::Deserializer;
use std::collections::{HashSet, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Instant;
use tauri::{AppHandle, Emitter, Manager};
use tokio::task::JoinSet;

static PREFETCH_RUNNING: AtomicBool = AtomicBool::new(false);
static LAST_PREFETCH_ERROR: Mutex<Option<String>> = Mutex::new(None);
static CITY_FETCH_RUNNING: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

const MAX_CONCURRENT_POI_REQUESTS: usize = 3;
const MAX_PAGES_PER_KEYWORD: u32 = 3;

const POI_KEYWORDS: &[&str] = &[
    "风景名胜",
    "森林公园",
    "自然保护区",
    "地质公园",
    "山峰",
    "湿地",
    "湖泊",
    "自然风景",
];

struct PageJob {
    keyword: String,
    page: u32,
}

struct PageFetchResult {
    keyword: String,
    page: u32,
    pois: Vec<AmapPoi>,
    elapsed_ms: u128,
}

pub async fn fetch_city_poi_network(
    regions: &Regions,
    amap_key: &str,
    city_code: &str,
) -> Result<Vec<PoiRecord>> {
    fetch_city_poi_network_with(regions, amap_key, city_code, |_| Ok(())).await
}

pub async fn fetch_city_poi_network_with<F>(
    regions: &Regions,
    amap_key: &str,
    city_code: &str,
    mut on_batch: F,
) -> Result<Vec<PoiRecord>>
where
    F: FnMut(&[PoiRecord]) -> Result<()>,
{
    if amap_key.is_empty() {
        anyhow::bail!("高德 API Key 未配置");
    }

    let (province_name, city_name) = regions
        .find_city(city_code)
        .ok_or_else(|| anyhow::anyhow!("unknown city code {}", city_code))?;

    eprintln!(
        "[poi] fetch start city={city_code} ({province_name}/{city_name}) keywords={} concurrency={MAX_CONCURRENT_POI_REQUESTS}",
        POI_KEYWORDS.len()
    );

    let client = Client::builder().timeout(std::time::Duration::from_secs(15)).build()?;
    let mut collected = Vec::new();
    let mut seen_ids = HashSet::new();

    let mut pending: VecDeque<PageJob> = POI_KEYWORDS
        .iter()
        .map(|keyword| PageJob {
            keyword: (*keyword).to_string(),
            page: 1,
        })
        .collect();
    let mut in_flight = JoinSet::new();

    while !pending.is_empty() || !in_flight.is_empty() {
        while in_flight.len() < MAX_CONCURRENT_POI_REQUESTS {
            let Some(job) = pending.pop_front() else {
                break;
            };
            let client = client.clone();
            let amap_key = amap_key.to_string();
            let city_code_owned = city_code.to_string();
            let keyword = job.keyword.clone();
            let page = job.page;
            in_flight.spawn(async move {
                fetch_amap_page(&client, &amap_key, &city_code_owned, &keyword, page).await
            });
        }

        let Some(joined) = in_flight.join_next().await else {
            break;
        };

        let PageFetchResult {
            keyword,
            page,
            pois,
            elapsed_ms,
        } = joined??;

        eprintln!(
            "[poi] response city={city_code} keyword={keyword} page={page} count={} ({elapsed_ms}ms)",
            pois.len()
        );

        if !pois.is_empty() && page < MAX_PAGES_PER_KEYWORD {
            pending.push_back(PageJob {
                keyword: keyword.clone(),
                page: page + 1,
            });
        }

        let mut batch = Vec::new();
        for p in pois {
            if !amap_poi_in_city(&p, city_code, &city_name) {
                eprintln!(
                    "[poi] skip out-of-city city={city_code} keyword={keyword} page={page} id={} name={} adcode={} cityname={}",
                    p.id, p.name, p.adcode, p.cityname
                );
                continue;
            }
            let poi = map_amap_poi(&p, city_code, &city_name, &province_name);
            if poi.latitude == 0.0 && poi.longitude == 0.0 {
                continue;
            }
            if is_secondary_poi_name(&poi.name) {
                eprintln!(
                    "[poi] skip sub-poi city={city_code} keyword={keyword} page={page} id={} name={}",
                    poi.poi_id, poi.name
                );
                continue;
            }
            if seen_ids.insert(poi.poi_id.clone()) {
                eprintln!(
                    "[poi] poi ready city={city_code} keyword={keyword} page={page} id={} name={}",
                    poi.poi_id, poi.name
                );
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
    }

    if collected.is_empty() {
        anyhow::bail!(
            "未找到该城市的自然景点 POI。请确认高德 Key 已开通「Web 服务」权限（仅 JS API 无法拉取 POI）"
        );
    }

    Ok(collected)
}

async fn fetch_amap_page(
    client: &Client,
    amap_key: &str,
    city_code: &str,
    keyword: &str,
    page: u32,
) -> Result<PageFetchResult> {
    let started = Instant::now();
    let search_city = amap_search_adcode(city_code);
    let url = format!(
        "https://restapi.amap.com/v3/place/text?key={}&keywords={}&city={}&citylimit=true&offset=25&page={}&extensions=all",
        amap_key,
        urlencoding::encode(keyword),
        search_city,
        page
    );
    eprintln!("[poi] request city={city_code} search_city={search_city} keyword={keyword} page={page}");
    let body = match client.get(&url).send().await {
        Ok(resp) => resp
            .text()
            .await
            .map_err(|err| anyhow::anyhow!("高德 POI 请求失败: 网络读取失败（{err}）"))?,
        Err(err) if err.is_timeout() => anyhow::bail!("高德 POI 请求失败: 请求超时"),
        Err(err) => anyhow::bail!("高德 POI 请求失败: 网络错误（{err}）"),
    };
    let elapsed_ms = started.elapsed().as_millis();
    let resp: AmapPlaceResponse = serde_json::from_str(&body).map_err(|err| {
        eprintln!(
            "[poi] parse error city={city_code} keyword={keyword} page={page}: {err} ({elapsed_ms}ms)"
        );
        anyhow::anyhow!("高德 POI 请求失败: 响应无法解析（{err}）")
    })?;
    if resp.status != "1" {
        let info = resp.info.unwrap_or_else(|| "unknown".into());
        eprintln!("[poi] api error city={city_code} keyword={keyword} info={info} ({elapsed_ms}ms)");
        anyhow::bail!("{}", describe_amap_error("高德 POI 请求", &info));
    }
    Ok(PageFetchResult {
        keyword: keyword.to_string(),
        page,
        pois: resp.pois.unwrap_or_default(),
        elapsed_ms,
    })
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
    {
        let mut running = CITY_FETCH_RUNNING.lock().unwrap();
        if running.contains(&city_code) {
            eprintln!("[poi] city fetch already running code={city_code}");
            return false;
        }
        running.insert(city_code.clone());
    }

    eprintln!("[poi] city fetch spawn code={city_code} rebuild={rebuild}");
    tauri::async_runtime::spawn(async move {
        let result: Result<usize> = async {
            let state = app.state::<crate::state::AppState>();
            let root = state.storage_root()?;
            let amap_key = state.with_config(|c| c.amap_key.clone())?;
            if amap_key.is_empty() {
                anyhow::bail!("高德 API Key 未配置，请在设置中填写");
            }

            if rebuild {
                state.with_db(|db| db.delete_poi_by_city(&city_code))?;
            }

            let fetched_at = chrono::Local::now().to_rfc3339();
            let mut city_total = 0usize;
            let city_code_ref = city_code.as_str();

            let collected = fetch_city_poi_network_with(
                &state.regions,
                &amap_key,
                city_code_ref,
                |batch| {
                    state.with_db(|db| {
                        for poi in batch {
                            db.upsert_poi(poi, &fetched_at)?;
                        }
                        Ok(())
                    })?;
                    city_total += batch.len();
                    eprintln!(
                        "[poi] persisted city={city_code_ref} new={} total={city_total}",
                        batch.len()
                    );
                    emit_city_progress(&app, city_code_ref, batch.len(), city_total);
                    Ok(())
                },
            )
            .await?;

            write_poi_backup(&root, city_code_ref, &collected)?;
            if let Some(center) = median_poi_center(&collected) {
                let _ = write_city_center_cache(&root, city_code_ref, center);
            }
            eprintln!("[poi] city done code={city_code_ref} total={}", collected.len());

            let recommendation = state.with_config(|c| c.recommendation.clone())?;
            let _ = state.with_db(|db| try_lock_after_poi_fetch(db, &state.regions, &recommendation))?;

            Ok(collected.len())
        }
        .await;

        if let Err(err) = &result {
            let message = err.to_string();
            eprintln!("[poi] city failed code={city_code}: {err:#}");
            set_prefetch_error(message.clone());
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
    let mut districts = collect_county_districts(&fetch_amap_districts(amap_key, city_code, 1).await?, city_code);
    if districts.is_empty() {
        districts = collect_county_districts(&fetch_amap_districts(amap_key, city_code, 2).await?, city_code);
    }
    districts.sort_by(|a, b| a.code.cmp(&b.code));
    Ok(districts)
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
    let client = Client::builder().timeout(std::time::Duration::from_secs(10)).build()?;
    let url = format!(
        "https://restapi.amap.com/v3/geocode/regeo?location={longitude},{latitude}&extensions=base&key={amap_key}"
    );
    let body = client.get(&url).send().await?.text().await?;
    let resp: AmapRegeoResponse = serde_json::from_str(&body)?;
    if resp.status != "1" {
        let info = resp.info.unwrap_or_else(|| "unknown".into());
        anyhow::bail!("{}", describe_amap_error("高德逆地理编码", &info));
    }
    let province = resp
        .regeocode
        .map(|r| r.address_component.province)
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
    let body = client.get(&url).send().await?.text().await?;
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
        anyhow::bail!(
            "无法识别当前省份。请关闭 VPN / iCloud 专用代理后重试，或手动勾选省份。"
        );
    }
    Ok(resp.province)
}

async fn fetch_amap_districts(amap_key: &str, keywords: &str, subdistrict: u8) -> Result<Vec<AmapDistrict>> {
    if amap_key.is_empty() {
        anyhow::bail!("高德 API Key 未配置");
    }
    let client = Client::builder().timeout(std::time::Duration::from_secs(10)).build()?;
    let url = format!(
        "https://restapi.amap.com/v3/config/district?keywords={keywords}&subdistrict={subdistrict}&extensions=base&key={amap_key}"
    );
    let body = client.get(&url).send().await?.text().await?;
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

fn collect_county_districts_into(items: &[AmapDistrict], city_code: &str, result: &mut Vec<DistrictRef>) {
    for item in items {
        if is_county_level(&item.level, &item.name)
            && item.adcode != city_code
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

pub fn filter_primary_pois(pois: Vec<PoiRecord>) -> Vec<PoiRecord> {
    pois.into_iter()
        .filter(|poi| !is_secondary_poi_name(&poi.name))
        .collect()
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

fn map_amap_poi(
    p: &AmapPoi,
    city_code: &str,
    city_name: &str,
    province_name: &str,
) -> PoiRecord {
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
        favorited: false,
        visited: false,
        spot_id: None,
    }
}

pub fn persist_city_poi(
    db: &crate::db::Database,
    city_code: &str,
    rebuild: bool,
    collected: &[PoiRecord],
    storage_root: &Path,
) -> Result<usize> {
    if rebuild {
        db.delete_poi_by_city(city_code)?;
    }

    let fetched_at = chrono::Local::now().to_rfc3339();
    for poi in collected {
        db.upsert_poi(poi, &fetched_at)?;
    }

    write_poi_backup(storage_root, city_code, collected)?;
    if let Some(center) = median_poi_center(collected) {
        let _ = write_city_center_cache(storage_root, city_code, center);
    }

    Ok(collected.len())
}

fn write_poi_backup(storage_root: &Path, city_code: &str, collected: &[PoiRecord]) -> Result<()> {
    let backup_dir = poi_cache_dir(storage_root);
    std::fs::create_dir_all(&backup_dir)?;
    let backup_path = backup_dir.join(format!("{city_code}.json"));
    std::fs::write(backup_path, serde_json::to_string_pretty(collected)?)?;
    Ok(())
}

fn poi_cache_dir(storage_root: &Path) -> std::path::PathBuf {
    crate::config::cache_root(storage_root).join("poi")
}

fn city_center_cache_path(storage_root: &Path, city_code: &str) -> std::path::PathBuf {
    poi_cache_dir(storage_root).join(format!("{city_code}.center.json"))
}

fn city_districts_cache_path(storage_root: &Path, city_code: &str) -> std::path::PathBuf {
    poi_cache_dir(storage_root).join(format!("{city_code}.districts.json"))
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

pub fn write_city_center_cache(storage_root: &Path, city_code: &str, center: [f64; 2]) -> Result<()> {
    std::fs::create_dir_all(poi_cache_dir(storage_root))?;
    std::fs::write(
        city_center_cache_path(storage_root, city_code),
        serde_json::to_string(&center)?,
    )?;
    Ok(())
}

pub fn read_city_districts_cache(storage_root: &Path, city_code: &str) -> Option<Vec<DistrictRef>> {
    let text = std::fs::read_to_string(city_districts_cache_path(storage_root, city_code)).ok()?;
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

pub async fn fetch_city_poi(
    db: &crate::db::Database,
    regions: &Regions,
    amap_key: &str,
    city_code: &str,
    rebuild: bool,
    storage_root: &Path,
) -> Result<usize> {
    let collected = fetch_city_poi_network(regions, amap_key, city_code).await?;
    persist_city_poi(db, city_code, rebuild, &collected, storage_root)
}

pub fn needs_poi_prefetch(app: &AppHandle) -> Result<bool> {
    let state = app.state::<crate::state::AppState>();
    let onboarding = state.with_config(|c| c.onboarding_complete)?;
    if !onboarding {
        return Ok(false);
    }

    let recommendation = state.with_config(|c| c.recommendation.clone())?;
    let city_codes = resolve_city_codes(&state.regions, &recommendation);
    if city_codes.is_empty() {
        return Ok(false);
    }

    state.with_db(|db| {
        let candidates = db.get_pois_by_city_codes(&city_codes)?;
        Ok(candidates.is_empty())
    })
}

pub fn maybe_start_prefetch(app: AppHandle) -> Result<bool> {
    match needs_poi_prefetch(&app) {
        Ok(false) => {
            eprintln!("[poi] prefetch skipped: cache already has POI data or onboarding incomplete");
            Ok(false)
        }
        Ok(true) => {
            let state = app.state::<crate::state::AppState>();
            let recommendation = state.with_config(|c| c.recommendation.clone())?;
            let city_codes = resolve_city_codes(&state.regions, &recommendation);
            eprintln!("[poi] prefetch needed for {} cities", city_codes.len());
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
    if PREFETCH_RUNNING.swap(true, Ordering::SeqCst) {
        eprintln!("[poi] prefetch already running, skip duplicate spawn");
        return;
    }

    clear_prefetch_error();
    eprintln!("[poi] prefetch spawn cities={}", city_codes.len());
    tauri::async_runtime::spawn(async move {
        let started = Instant::now();
        for (index, code) in city_codes.iter().enumerate() {
            if let Some(err) = last_prefetch_error() {
                if is_fatal_amap_error(&err) {
                    eprintln!("[poi] prefetch aborted after fatal error: {err}");
                    break;
                }
            }
            eprintln!("[poi] prefetch city {}/{} code={code}", index + 1, city_codes.len());
            spawn_city_poi_fetch(app.clone(), code.clone(), false);
            while CITY_FETCH_RUNNING.lock().unwrap().contains(code) {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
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
        "10019" | "10020" | "10021" | "10026" | "10029" | "10044"
        | "CUQPS_HAS_EXCEEDED_THE_LIMIT" | "CQPS_HAS_EXCEEDED_THE_LIMIT" => {
            "调用频率超限，请稍后再试"
        }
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
    regeocode: Option<AmapRegeocode>,
}

#[derive(Debug, Deserialize)]
struct AmapRegeocode {
    #[serde(rename = "addressComponent")]
    address_component: AmapAddressComponent,
}

#[derive(Debug, Deserialize)]
struct AmapAddressComponent {
    #[serde(default, deserialize_with = "deserialize_flexible_string")]
    province: String,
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
    #[serde(default, rename = "type", deserialize_with = "deserialize_flexible_string")]
    type_: String,
    photos: Option<Vec<AmapPhoto>>,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn photo(url: &str) -> AmapPhoto {
        AmapPhoto {
            url: url.into(),
        }
    }

    #[test]
    fn pick_best_cover_url_prefers_type_pic_over_thumbnail() {
        let photos = vec![
            photo("http://store.is.autonavi.com/showpic/833683653da28ba0fc3b622708a29123"),
            photo("http://store.is.autonavi.com/showpic/5471372d7d5ac6c6e09a441e8f6dcf01"),
            photo("https://store.is.autonavi.com/showpic/21390eea6ca392e70000002739378659?type=pic"),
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
        let photos = vec![photo("http://example.com/a.jpg"), photo("http://example.com/b.jpg")];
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
            normalize_cover_url("http://store.is.autonavi.com/showpic/833683653da28ba0fc3b622708a29123"),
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
        assert_eq!(regeo.regeocode.unwrap().address_component.province, "江苏省");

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
            photos: None,
        };
        assert!(amap_poi_in_city(&beijing, "110100", "北京市"));
        assert!(!amap_poi_in_city(&guixi, "110100", "北京市"));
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
            favorited: false,
            visited: false,
            spot_id: None,
        }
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
        assert!(describe_amap_error("高德 POI 请求", "DAILY_QUERY_OVER_LIMIT")
            .contains("高德 POI 请求失败"));
    }

    #[test]
    fn amap_error_reason_keeps_unknown_code() {
        assert_eq!(amap_error_reason("SOME_NEW_CODE"), "SOME_NEW_CODE");
    }

    #[test]
    fn quota_and_invalid_key_are_fatal() {
        assert!(is_fatal_amap_error("高德 POI 请求失败: 今日调用量已超额（USER_DAILY_QUERY_OVER_LIMIT）"));
        assert!(is_fatal_amap_error("高德 POI 请求失败: Key 无效，请确认填写的是 Web 服务 Key"));
        assert!(!is_fatal_amap_error("未找到该城市的自然景点 POI"));
    }
}
