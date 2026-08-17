use crate::daily::{resolve_city_codes, try_lock_after_poi_fetch};
use crate::models::PoiRecord;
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
            let city_name = city_name.clone();
            let city_code_owned = city_code.to_string();
            let keyword = job.keyword.clone();
            let page = job.page;
            in_flight.spawn(async move {
                fetch_amap_page(&client, &amap_key, &city_name, &city_code_owned, &keyword, page).await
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
            let poi = map_amap_poi(&p, city_code, &city_name, &province_name);
            if poi.latitude == 0.0 && poi.longitude == 0.0 {
                continue;
            }
            if seen_ids.insert(poi.poi_id.clone()) {
                eprintln!(
                    "[poi] poi ready city={city_code} keyword={keyword} page={page} id={} name={}",
                    poi.poi_id, poi.name
                );
                collected.push(poi.clone());
                batch.push(poi);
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
    city_name: &str,
    city_code: &str,
    keyword: &str,
    page: u32,
) -> Result<PageFetchResult> {
    let started = Instant::now();
    let url = format!(
        "https://restapi.amap.com/v3/place/text?key={}&keywords={}&city={}&citylimit=true&offset=25&page={}&extensions=all",
        amap_key,
        urlencoding::encode(keyword),
        urlencoding::encode(city_name),
        page
    );
    eprintln!("[poi] request city={city_code} keyword={keyword} page={page}");
    let body = client.get(&url).send().await?.text().await?;
    let elapsed_ms = started.elapsed().as_millis();
    let resp: AmapPlaceResponse = serde_json::from_str(&body).map_err(|err| {
        eprintln!(
            "[poi] parse error city={city_code} keyword={keyword} page={page}: {err} ({elapsed_ms}ms)"
        );
        err
    })?;
    if resp.status != "1" {
        let info = resp.info.unwrap_or_else(|| "unknown".into());
        eprintln!("[poi] api error city={city_code} keyword={keyword} info={info} ({elapsed_ms}ms)");
        anyhow::bail!("高德 POI 请求失败: {info}");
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
            eprintln!("[poi] city done code={city_code_ref} total={}", collected.len());

            let recommendation = state.with_config(|c| c.recommendation.clone())?;
            let _ = state.with_db(|db| try_lock_after_poi_fetch(db, &state.regions, &recommendation))?;

            Ok(collected.len())
        }
        .await;

        {
            let mut running = CITY_FETCH_RUNNING.lock().unwrap();
            running.remove(&city_code);
        }

        match result {
            Ok(total) => {
                let _ = app.emit(
                    "poi-city-done",
                    serde_json::json!({ "cityCode": city_code, "total": total }),
                );
            }
            Err(err) => {
                eprintln!("[poi] city failed code={city_code}: {err:#}");
                let _ = app.emit(
                    "poi-city-error",
                    serde_json::json!({ "cityCode": city_code, "error": err.to_string() }),
                );
            }
        }
    });

    true
}

pub async fn fetch_city_center(amap_key: &str, city_code: &str) -> Result<(f64, f64)> {
    if amap_key.is_empty() {
        anyhow::bail!("高德 API Key 未配置");
    }
    let client = Client::builder().timeout(std::time::Duration::from_secs(10)).build()?;
    let url = format!(
        "https://restapi.amap.com/v3/config/district?keywords={city_code}&subdistrict=0&extensions=base&key={amap_key}"
    );
    let body = client.get(&url).send().await?.text().await?;
    let resp: AmapDistrictResponse = serde_json::from_str(&body)?;
    if resp.status != "1" {
        let info = resp.info.unwrap_or_else(|| "unknown".into());
        anyhow::bail!("高德城市定位失败: {info}");
    }
    let center = resp
        .districts
        .and_then(|items| items.into_iter().next())
        .and_then(|d| d.center)
        .ok_or_else(|| anyhow::anyhow!("未找到城市中心坐标"))?;
    let parts: Vec<&str> = center.split(',').collect();
    if parts.len() != 2 {
        anyhow::bail!("invalid center {center}");
    }
    Ok((
        parts[0].parse().unwrap_or(0.0),
        parts[1].parse().unwrap_or(0.0),
    ))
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
    if url.contains("showpic/") && !url.contains("type=pic") {
        if url.contains('?') {
            format!("{url}&type=pic")
        } else {
            format!("{url}?type=pic")
        }
    } else {
        url.to_string()
    }
}

pub fn normalize_poi_cover(mut poi: PoiRecord) -> PoiRecord {
    poi.cover_url = normalize_cover_url(&poi.cover_url);
    poi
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

    Ok(collected.len())
}

fn write_poi_backup(storage_root: &Path, city_code: &str, collected: &[PoiRecord]) -> Result<()> {
    let backup_dir = crate::config::cache_root(storage_root).join("poi");
    std::fs::create_dir_all(&backup_dir)?;
    let backup_path = backup_dir.join(format!("{city_code}.json"));
    std::fs::write(backup_path, serde_json::to_string_pretty(collected)?)?;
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
    if !needs_poi_prefetch(&app)? {
        eprintln!("[poi] prefetch skipped: cache already has POI data or onboarding incomplete");
        return Ok(false);
    }

    let state = app.state::<crate::state::AppState>();
    let recommendation = state.with_config(|c| c.recommendation.clone())?;
    let city_codes = resolve_city_codes(&state.regions, &recommendation);
    eprintln!("[poi] prefetch needed for {} cities", city_codes.len());
    spawn_prefetch(app, city_codes);
    Ok(true)
}

pub fn spawn_prefetch(app: tauri::AppHandle, city_codes: Vec<String>) {
    if PREFETCH_RUNNING.swap(true, Ordering::SeqCst) {
        eprintln!("[poi] prefetch already running, skip duplicate spawn");
        return;
    }

    eprintln!("[poi] prefetch spawn cities={}", city_codes.len());
    tauri::async_runtime::spawn(async move {
        let started = Instant::now();
        for (index, code) in city_codes.iter().enumerate() {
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
        let _ = app.emit("poi-prefetch-done", ());
    });
}

#[derive(Debug, Deserialize)]
struct AmapDistrictResponse {
    status: String,
    info: Option<String>,
    districts: Option<Vec<AmapDistrict>>,
}

#[derive(Debug, Deserialize)]
struct AmapDistrict {
    center: Option<String>,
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
        assert!(picked == "http://example.com/a.jpg" || picked == "http://example.com/b.jpg");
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
            "http://store.is.autonavi.com/showpic/833683653da28ba0fc3b622708a29123?type=pic"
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
}
