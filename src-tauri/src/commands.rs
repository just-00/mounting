use crate::config;
use crate::daily::{compute_daily_spot, resolve_city_codes};
use crate::media;
use crate::models::{
    AmapStatus, AppConfig, DailySpotResponse, DistrictRef, LlmStatus, MediaRecord, NormalizedRoute,
    NoteRecord, PoiRecord, RegionsData, ResolvedLocation, RouteDetail, RouteRecord,
    RouteSearchResponse, SetupStatus, SpotRecord, TwoBuluSessionStatus,
};
use crate::poi::{
    bundled_city_districts, bundled_district_streets, city_poi_caches_complete,
    district_poi_fetch_complete, ensure_amap_status, filter_explore_subsidiaries,
    filter_explore_subsidiaries_with, filter_primary_pois, load_city_center, load_city_districts,
    load_district_streets, locate_province_from_amap, mark_amap_session_dead, maybe_start_prefetch,
    median_poi_center, normalize_poi_cover, resolve_location as resolve_location_from_amap,
    spawn_city_poi_fetch_with, spawn_prefetch, write_city_districts_cache,
};
use crate::routes;
use crate::state::AppState;
use std::collections::HashMap;
use std::path::PathBuf;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;

#[tauri::command]
pub fn get_setup_status(state: State<'_, AppState>) -> Result<SetupStatus, String> {
    state
        .with_config(|c| SetupStatus {
            onboarding_complete: c.onboarding_complete,
            storage_root: c.storage_root.clone(),
        })
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn default_storage_directory(app: AppHandle) -> Result<String, String> {
    app.path()
        .app_data_dir()
        .map(|p| p.to_string_lossy().to_string())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn pick_storage_directory(app: AppHandle) -> Result<Option<String>, String> {
    let picked = app
        .dialog()
        .file()
        .set_title("选择数据存储目录")
        .blocking_pick_folder();
    Ok(picked.map(|p| p.to_string()))
}

#[tauri::command]
pub fn initialize_storage(state: State<'_, AppState>, path: String) -> Result<AppConfig, String> {
    let root = PathBuf::from(&path);
    let mut config = config::load_config(&root).unwrap_or_else(|_| AppConfig::default());
    config.storage_root = Some(path);
    state
        .init_storage(&root, config.clone())
        .map_err(|e| e.to_string())?;
    Ok(config)
}

#[tauri::command]
pub fn get_config(state: State<'_, AppState>) -> Result<AppConfig, String> {
    if let Ok(root) = state.storage_root() {
        let loaded = config::load_config(&root).map_err(|e| e.to_string())?;
        *state.config.lock().unwrap() = loaded.clone();
        return Ok(loaded);
    }
    state.with_config(|c| c.clone()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn save_config(state: State<'_, AppState>, config: AppConfig) -> Result<AppConfig, String> {
    let (old_recommendation, old_key, old_llm) = state
        .with_config(|c| {
            (
                c.recommendation.clone(),
                c.amap_key.trim().to_string(),
                crate::config::llm_fingerprint(c),
            )
        })
        .map_err(|e| e.to_string())?;
    state
        .update_config(config.clone())
        .map_err(|e| e.to_string())?;
    if old_key != config.amap_key.trim() {
        state.invalidate_amap_status();
    }
    if old_llm != crate::config::llm_fingerprint(&config) {
        state.invalidate_llm_status();
    }
    if config.recommendation != old_recommendation && !state.effective_amap_key().is_empty() {
        let city_codes = resolve_city_codes(&state.regions, &config.recommendation);
        spawn_prefetch(state.app.clone(), city_codes);
    }
    Ok(config)
}

#[tauri::command]
pub async fn check_amap_status(app: AppHandle) -> Result<AmapStatus, String> {
    ensure_amap_status(&app).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn check_llm_status(app: AppHandle) -> Result<LlmStatus, String> {
    crate::explore_qa::ensure_llm_status(&app).await
}

#[tauri::command]
pub fn get_regions(state: State<'_, AppState>) -> Result<RegionsData, String> {
    Ok(state.regions.data().clone())
}

#[tauri::command]
pub fn get_cached_regions(state: State<'_, AppState>) -> Result<RegionsData, String> {
    let codes = state
        .with_db(|db| db.list_cached_city_codes())
        .map_err(|e| e.to_string())?;
    Ok(state.regions.filtered_by_city_codes(&codes))
}

#[derive(serde::Serialize)]
pub struct DeviceLocation {
    pub longitude: f64,
    pub latitude: f64,
}

#[tauri::command]
pub async fn get_device_location(app: AppHandle) -> Result<DeviceLocation, String> {
    #[cfg(target_os = "macos")]
    {
        let (longitude, latitude) = crate::macos_location::request_location(&app).await?;
        return Ok(DeviceLocation {
            longitude,
            latitude,
        });
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        Err("当前系统不支持原生定位".into())
    }
}

#[tauri::command]
pub async fn locate_current_province(
    state: State<'_, AppState>,
    amap_key: Option<String>,
    longitude: Option<f64>,
    latitude: Option<f64>,
    raw_province: Option<String>,
) -> Result<String, String> {
    let provinces = state.regions.data().provinces.clone();
    let raw = if let Some(raw) = raw_province.filter(|s| !s.trim().is_empty()) {
        raw
    } else {
        let key = match amap_key.filter(|k| !k.trim().is_empty()) {
            Some(key) => key,
            None => state.amap_key(),
        };
        if key.trim().is_empty() {
            return Err("请先填写高德 API Key".into());
        }
        locate_province_from_amap(&key, longitude, latitude)
            .await
            .map_err(|e| {
                mark_amap_session_dead(&state.app, &e.to_string());
                e.to_string()
            })?
    };
    crate::regions::match_province_name(&provinces, &raw)
        .ok_or_else(|| format!("未能匹配到推荐省份：{raw}"))
}

#[tauri::command]
pub fn get_pois_by_city(
    state: State<'_, AppState>,
    city_code: String,
) -> Result<Vec<PoiRecord>, String> {
    state
        .with_db(|db| db.get_pois_by_city(&city_code))
        .map(|pois| {
            let filtered: Vec<_> = filter_explore_subsidiaries(filter_primary_pois(pois))
                .into_iter()
                .map(normalize_poi_cover)
                .collect();
            eprintln!(
                "[poi] {:<8} spots    city={city_code} count={} (db cache)",
                "cached",
                filtered.len()
            );
            filtered
        })
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_pois_in_bounds(
    state: State<'_, AppState>,
    min_lng: f64,
    min_lat: f64,
    max_lng: f64,
    max_lat: f64,
) -> Result<Vec<PoiRecord>, String> {
    state
        .with_db(|db| {
            let pois = db.get_pois_in_bounds(min_lng, min_lat, max_lng, max_lat, 500)?;
            let extra = db.load_missing_parents(&pois)?;
            Ok(filter_explore_subsidiaries_with(
                filter_primary_pois(pois),
                &extra,
            ))
        })
        .map(|pois| {
            let filtered: Vec<_> = pois.into_iter().map(normalize_poi_cover).collect();
            eprintln!(
                "[poi] {:<8} spots    bounds count={} (db cache)",
                "cached",
                filtered.len()
            );
            filtered
        })
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_city_center(
    state: State<'_, AppState>,
    city_code: String,
) -> Result<[f64; 2], String> {
    let root = state.storage_root().map_err(|e| e.to_string())?;
    let from_pois = state
        .with_db(|db| db.get_pois_by_city(&city_code))
        .ok()
        .and_then(|pois| median_poi_center(&pois));
    let amap_key = state.effective_amap_key();
    load_city_center(&root, &amap_key, &city_code, from_pois)
        .await
        .map_err(|e| {
            mark_amap_session_dead(&state.app, &e.to_string());
            e.to_string()
        })
}

#[tauri::command]
pub async fn get_city_districts(
    state: State<'_, AppState>,
    city_code: String,
) -> Result<Vec<DistrictRef>, String> {
    let root = state.storage_root().map_err(|e| e.to_string())?;
    let cache_only = state.is_cache_only();
    let amap_key = state.effective_amap_key();
    let mut list = load_city_districts(&root, &amap_key, &city_code)
        .await
        .map_err(|e| {
            mark_amap_session_dead(&state.app, &e.to_string());
            e.to_string()
        })?;
    if list.is_empty() {
        if let Some(bundled) = bundled_city_districts(&state.app, &city_code) {
            let _ = write_city_districts_cache(&root, &city_code, &bundled);
            list = bundled;
        }
    }
    if cache_only {
        let codes = state
            .with_db(|db| db.list_cached_district_codes(&city_code))
            .map_err(|e| e.to_string())?;
        let filtered: Vec<_> = list
            .iter()
            .filter(|district| codes.contains(&district.code))
            .cloned()
            .collect();
        if !filtered.is_empty() {
            list = filtered;
        }
    }
    Ok(list)
}

#[tauri::command]
pub async fn get_district_streets(
    state: State<'_, AppState>,
    district_code: String,
) -> Result<Vec<DistrictRef>, String> {
    if district_code.is_empty() {
        return Ok(Vec::new());
    }
    let root = state.storage_root().map_err(|e| e.to_string())?;
    let amap_key = state.effective_amap_key();
    let list = load_district_streets(&root, &amap_key, &district_code)
        .await
        .map_err(|e| {
            mark_amap_session_dead(&state.app, &e.to_string());
            e.to_string()
        })?;
    if !list.is_empty() {
        return Ok(list);
    }
    Ok(bundled_district_streets(&state.app, &district_code).unwrap_or_default())
}

#[tauri::command]
pub async fn resolve_location(
    state: State<'_, AppState>,
    longitude: f64,
    latitude: f64,
) -> Result<ResolvedLocation, String> {
    let amap_key = state.amap_key();
    if amap_key.is_empty() {
        return Err("请先填写高德 API Key".into());
    }
    resolve_location_from_amap(&state.regions, &amap_key, longitude, latitude)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn ensure_city_poi(
    state: State<'_, AppState>,
    city_code: String,
    rebuild: Option<bool>,
    background: Option<bool>,
    district_code: Option<String>,
) -> Result<usize, String> {
    let rebuild = rebuild.unwrap_or(false);
    let background = background.unwrap_or(false);
    let root = state.storage_root().map_err(|e| e.to_string())?;
    let amap_key = state.effective_amap_key();
    if amap_key.trim().is_empty() {
        let count = state
            .with_db(|db| db.count_pois_by_city(&city_code))
            .map_err(|e| e.to_string())?;
        eprintln!("[poi] {:<8} city     {city_code} spots={count} fetch=skip no-amap-key", "cached");
        return Ok(count);
    }
    let district = district_code
        .as_deref()
        .map(str::trim)
        .filter(|code| !code.is_empty());
    if !rebuild && city_poi_caches_complete(&root, &city_code) {
        let count = state
            .with_db(|db| db.count_pois_by_city(&city_code))
            .map_err(|e| e.to_string())?;
        eprintln!(
            "[poi] {:<8} city     {city_code} spots={count} fetch=skip already-complete",
            "cached"
        );
        return Ok(count);
    }
    if !rebuild {
        if let Some(district) = district {
            if district_poi_fetch_complete(&root, &city_code, district) {
                let count = state
                    .with_db(|db| db.count_pois_by_city(&city_code))
                    .map_err(|e| e.to_string())?;
                eprintln!(
                    "[poi] {:<8} district {city_code}/{district} spots={count} fetch=skip already-complete",
                    "cached"
                );
                return Ok(count);
            }
        }
    }
    spawn_city_poi_fetch_with(
        state.app.clone(),
        city_code,
        rebuild,
        background,
        false,
        district.map(ToString::to_string),
    );
    Ok(0)
}

#[tauri::command]
pub fn ensure_poi_prefetch(state: State<'_, AppState>) -> Result<bool, String> {
    maybe_start_prefetch(state.app.clone()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn start_poi_prefetch(state: State<'_, AppState>) -> Result<(), String> {
    if state.effective_amap_key().is_empty() {
        return Err(state
            .current_amap_status()
            .reason
            .unwrap_or_else(|| "高德 API 无法连通".into()));
    }
    let recommendation = state
        .with_config(|c| c.recommendation.clone())
        .map_err(|e| e.to_string())?;
    let city_codes = resolve_city_codes(&state.regions, &recommendation);
    spawn_prefetch(state.app.clone(), city_codes);
    Ok(())
}

#[tauri::command]
pub fn get_daily_spot(state: State<'_, AppState>) -> Result<DailySpotResponse, String> {
    let recommendation = state
        .with_config(|c| c.recommendation.clone())
        .map_err(|e| e.to_string())?;
    let cache_only = state.is_cache_only();
    state
        .with_db(|db| compute_daily_spot(db, &state.regions, &recommendation, cache_only))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn search_routes(
    state: State<'_, AppState>,
    keyword: String,
    force_refresh: Option<bool>,
    page: Option<u32>,
    sort_type: Option<String>,
) -> Result<RouteSearchResponse, String> {
    let force_refresh = force_refresh.unwrap_or(false);
    let page = page.unwrap_or(1).max(1);
    let sort_type = sort_type.unwrap_or_else(|| "0".into());
    let providers: HashMap<String, bool> = state
        .with_config(|c| {
            c.route_providers
                .iter()
                .map(|(k, v)| (k.clone(), v.enabled))
                .collect()
        })
        .map_err(|e| e.to_string())?;
    let cache = {
        let guard = state.route_cache.lock().unwrap();
        guard
            .as_ref()
            .ok_or_else(|| "cache not initialized".to_string())?
            .clone()
    };
    let storage_root = state.storage_root().map_err(|e| e.to_string())?;
    let mut response = routes::search_all(
        &cache,
        &keyword,
        &providers,
        force_refresh,
        &storage_root,
        page,
        &sort_type,
        false,
    )
    .await
    .map_err(|e| e.to_string())?;
    state
        .with_db(|db| {
            routes::enrich_search_response(db, &mut response);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    Ok(response)
}

#[tauri::command]
pub async fn get_route_detail(
    state: State<'_, AppState>,
    provider: String,
    external_id: String,
    source_url: Option<String>,
    force_refresh: Option<bool>,
) -> Result<RouteDetail, String> {
    let force_refresh = force_refresh.unwrap_or(false);
    let cache = {
        let guard = state.route_cache.lock().unwrap();
        guard
            .as_ref()
            .ok_or_else(|| "cache not initialized".to_string())?
            .clone()
    };
    let storage_root = state.storage_root().map_err(|e| e.to_string())?;
    let mut detail = routes::get_detail(
        &cache,
        &provider,
        &external_id,
        source_url.as_deref(),
        force_refresh,
        &storage_root,
        false,
    )
    .await
    .map_err(|e| e.to_string())?;
    state
        .with_db(|db| {
            routes::enrich_detail(db, &mut detail);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    Ok(detail)
}

#[tauri::command]
pub fn get_two_bulu_session_status(
    state: State<'_, AppState>,
) -> Result<TwoBuluSessionStatus, String> {
    let root = state.storage_root().map_err(|e| e.to_string())?;
    crate::routes::two_bulu::session_status(&root).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn import_two_bulu_cookies(
    state: State<'_, AppState>,
    cookie_header: String,
) -> Result<TwoBuluSessionStatus, String> {
    let root = state.storage_root().map_err(|e| e.to_string())?;
    crate::routes::two_bulu::import_cookies_from_header(&root, cookie_header.trim())
        .map_err(|e| e.to_string())?;
    crate::routes::two_bulu::session_status(&root).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn toggle_spot_favorite(state: State<'_, AppState>, poi: PoiRecord) -> Result<bool, String> {
    state
        .with_db(|db| db.toggle_spot_favorite(&poi))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn toggle_spot_visited(state: State<'_, AppState>, poi: PoiRecord) -> Result<bool, String> {
    state
        .with_db(|db| db.toggle_spot_visited(&poi))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn toggle_route_favorite(
    state: State<'_, AppState>,
    route: NormalizedRoute,
) -> Result<bool, String> {
    state
        .with_db(|db| db.toggle_route_favorite(&route))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn toggle_route_visited(
    state: State<'_, AppState>,
    route: NormalizedRoute,
) -> Result<bool, String> {
    state
        .with_db(|db| db.toggle_route_visited(&route))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_spot_records(
    state: State<'_, AppState>,
    mode: String,
) -> Result<Vec<SpotRecord>, String> {
    let (favorited, visited) = match mode.as_str() {
        "favorites" => (Some(true), None),
        "history" => (None, Some(true)),
        _ => (None, None),
    };
    state
        .with_db(|db| db.get_spots(favorited, visited))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_route_records(
    state: State<'_, AppState>,
    mode: String,
) -> Result<Vec<RouteRecord>, String> {
    let (favorited, visited) = match mode.as_str() {
        "favorites" => (Some(true), None),
        "history" => (None, Some(true)),
        _ => (None, None),
    };
    state
        .with_db(|db| db.get_routes(favorited, visited))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn add_note(
    state: State<'_, AppState>,
    entity_type: String,
    entity_id: String,
    content: String,
) -> Result<NoteRecord, String> {
    state
        .with_db(|db| db.add_note(&entity_type, &entity_id, &content))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_notes(
    state: State<'_, AppState>,
    entity_type: String,
    entity_id: String,
) -> Result<Vec<NoteRecord>, String> {
    state
        .with_db(|db| db.get_notes(&entity_type, &entity_id))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn upload_spot_media(
    app: AppHandle,
    state: State<'_, AppState>,
    spot_id: String,
) -> Result<MediaRecord, String> {
    upload_media(app, state, "spot", spot_id).await
}

#[tauri::command]
pub async fn upload_route_media(
    app: AppHandle,
    state: State<'_, AppState>,
    route_id: String,
) -> Result<MediaRecord, String> {
    upload_media(app, state, "route", route_id).await
}

async fn upload_media(
    app: AppHandle,
    state: State<'_, AppState>,
    entity_type: &str,
    entity_id: String,
) -> Result<MediaRecord, String> {
    let picked = app
        .dialog()
        .file()
        .add_filter(
            "media",
            &[
                "jpg", "jpeg", "png", "webp", "gif", "mp4", "mov", "avi", "mkv", "webm",
            ],
        )
        .set_title("选择照片或视频")
        .blocking_pick_file();
    let picked = picked.ok_or_else(|| "未选择文件".to_string())?;
    let picked_path = picked
        .into_path()
        .map_err(|e| format!("无效的文件路径: {e}"))?;
    let root = state.storage_root().map_err(|e| e.to_string())?;
    let (relative, media_type) =
        media::save_media_from_path(&root, entity_type, &entity_id, &picked_path)
            .map_err(|e| e.to_string())?;
    state
        .with_db(|db| db.add_media(entity_type, &entity_id, &relative, &media_type))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_media(
    state: State<'_, AppState>,
    entity_type: String,
    entity_id: String,
) -> Result<Vec<MediaRecord>, String> {
    state
        .with_db(|db| db.get_media(&entity_type, &entity_id))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn clear_route_cache(state: State<'_, AppState>) -> Result<(), String> {
    let cache = state.route_cache.lock().unwrap();
    let cache = cache
        .as_ref()
        .ok_or_else(|| "cache not initialized".to_string())?;
    cache.clear_all().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn change_storage_root(state: State<'_, AppState>, path: String) -> Result<AppConfig, String> {
    let root = PathBuf::from(&path);
    let mut config = config::load_config(&root).unwrap_or_else(|_| AppConfig::default());
    config.storage_root = Some(path);
    config.onboarding_complete = true;
    state
        .init_storage(&root, config.clone())
        .map_err(|e| e.to_string())?;
    Ok(config)
}

#[tauri::command]
pub fn complete_onboarding(
    state: State<'_, AppState>,
    config: AppConfig,
) -> Result<AppConfig, String> {
    let root = config
        .storage_root
        .as_ref()
        .ok_or_else(|| "请先选择存储目录".to_string())?;
    let root = PathBuf::from(root);
    let mut config = config;
    config.onboarding_complete = true;
    state
        .init_storage(&root, config.clone())
        .map_err(|e| e.to_string())?;
    Ok(config)
}

#[tauri::command]
pub fn get_media_absolute_path(
    state: State<'_, AppState>,
    relative: String,
) -> Result<String, String> {
    let root = state.storage_root().map_err(|e| e.to_string())?;
    Ok(media::absolute_media_path(&root, &relative)
        .to_string_lossy()
        .to_string())
}

#[tauri::command]
pub async fn llm_chat(
    state: State<'_, AppState>,
    request_id: String,
    messages: Vec<crate::explore_qa::ChatMessage>,
) -> Result<crate::explore_qa::LlmChatResponse, String> {
    crate::explore_qa::llm_chat(&state, request_id, messages).await
}

#[tauri::command]
pub async fn resolve_explore_candidates(
    app: AppHandle,
    request: crate::explore_qa::QaResolveRequest,
) -> Result<crate::explore_qa::QaDonePayload, String> {
    crate::explore_qa::resolve_candidates(app, request).await
}
