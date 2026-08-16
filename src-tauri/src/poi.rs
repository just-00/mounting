use crate::daily::{resolve_city_codes, try_lock_after_poi_fetch};
use crate::models::PoiRecord;
use crate::regions::Regions;
use anyhow::Result;
use reqwest::Client;
use serde::Deserialize;
use serde::de::Deserializer;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

static PREFETCH_RUNNING: AtomicBool = AtomicBool::new(false);

/// 两次 POI 请求之间的最小间隔，避免触发高德 QPS 限制。
const POI_REQUEST_INTERVAL: Duration = Duration::from_secs(1);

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
        "[poi] fetch start city={city_code} ({province_name}/{city_name}) keywords={}",
        POI_KEYWORDS.len()
    );

    let client = Client::builder().timeout(Duration::from_secs(15)).build()?;
    let mut collected = Vec::new();
    let mut is_first_request = true;

    for keyword in POI_KEYWORDS {
        let mut page = 1;
        loop {
            if !is_first_request {
                tokio::time::sleep(POI_REQUEST_INTERVAL).await;
            }
            is_first_request = false;

            let started = Instant::now();
            let url = format!(
                "https://restapi.amap.com/v3/place/text?key={}&keywords={}&city={}&citylimit=true&offset=25&page={}&extensions=all",
                amap_key,
                urlencoding::encode(keyword),
                urlencoding::encode(&city_name),
                page
            );
            eprintln!("[poi] request city={city_code} keyword={keyword} page={page}");
            let body = client.get(&url).send().await?.text().await?;
            let elapsed = started.elapsed().as_millis();
            let resp: AmapPlaceResponse = serde_json::from_str(&body).map_err(|err| {
                eprintln!(
                    "[poi] parse error city={city_code} keyword={keyword} page={page}: {err} ({elapsed}ms)"
                );
                err
            })?;
            if resp.status != "1" {
                let info = resp.info.unwrap_or_else(|| "unknown".into());
                eprintln!("[poi] api error city={city_code} keyword={keyword} info={info} ({elapsed}ms)");
                anyhow::bail!("高德 POI 请求失败: {info}");
            }
            let pois = resp.pois.unwrap_or_default();
            eprintln!(
                "[poi] response city={city_code} keyword={keyword} page={page} count={} ({elapsed}ms)",
                pois.len()
            );
            if pois.is_empty() {
                break;
            }

            for p in pois {
                let poi = map_amap_poi(
                    &p,
                    city_code,
                    &city_name,
                    &province_name,
                );
                if poi.latitude == 0.0 && poi.longitude == 0.0 {
                    continue;
                }
                if !collected.iter().any(|x: &PoiRecord| x.poi_id == poi.poi_id) {
                    collected.push(poi.clone());
                    eprintln!(
                        "[poi] poi ready city={city_code} keyword={keyword} page={page} id={} name={}",
                        poi.poi_id, poi.name
                    );
                    on_batch(std::slice::from_ref(&poi))?;
                }
            }

            if page >= 3 {
                break;
            }
            page += 1;
        }
    }

    if collected.is_empty() {
        anyhow::bail!(
            "未找到该城市的自然景点 POI。请确认高德 Key 已开通「Web 服务」权限（仅 JS API 无法拉取 POI）"
        );
    }

    Ok(collected)
}

pub async fn fetch_city_center(amap_key: &str, city_code: &str) -> Result<(f64, f64)> {
    if amap_key.is_empty() {
        anyhow::bail!("高德 API Key 未配置");
    }
    let client = Client::builder().timeout(Duration::from_secs(10)).build()?;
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
        cover_url: p
            .photos
            .as_ref()
            .and_then(|photos| photos.first().map(|ph| ph.url.clone()))
            .unwrap_or_default(),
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
            let result: Result<()> = async {
                let state = app.state::<crate::state::AppState>();
                let root = state.storage_root()?;
                let amap_key = state.with_config(|c| c.amap_key.clone())?;
                if amap_key.is_empty() {
                    eprintln!("[poi] abort: amap_key is empty");
                    anyhow::bail!("高德 API Key 未配置，请在设置中填写");
                }
                let fetched_at = chrono::Local::now().to_rfc3339();
                let mut city_total = 0usize;

                let collected = fetch_city_poi_network_with(
                    &state.regions,
                    &amap_key,
                    code,
                    |batch| {
                        state.with_db(|db| {
                            for poi in batch {
                                db.upsert_poi(poi, &fetched_at)?;
                            }
                            Ok(())
                        })?;
                        city_total += batch.len();
                        eprintln!("[poi] persisted city={code} new={} total={city_total}", batch.len());

                        let recommendation =
                            state.with_config(|c| c.recommendation.clone())?;
                        let locked = state.with_db(|db| {
                            try_lock_after_poi_fetch(db, &state.regions, &recommendation)
                        })?;
                        if locked.is_some() {
                            eprintln!("[poi] daily spot locked after city={code}");
                        }
                        let _ = app.emit(
                            "poi-prefetch-progress",
                            serde_json::json!({
                                "cityCode": code,
                                "count": batch.len(),
                                "total": city_total,
                            }),
                        );
                        Ok(())
                    },
                )
                .await?;

                write_poi_backup(&root, code, &collected)?;
                eprintln!("[poi] city done code={code} total={}", collected.len());
                Ok(())
            }
            .await;

            if let Err(err) = result {
                eprintln!("[poi] city failed code={code}: {err:#}");
                let _ = app.emit("poi-prefetch-error", err.to_string());
                break;
            }
            if index + 1 < city_codes.len() {
                tokio::time::sleep(POI_REQUEST_INTERVAL).await;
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
