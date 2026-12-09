use crate::db::Database;
use crate::models::{DailySpotResponse, RecommendationConfig};
use crate::poi::{
    filter_primary_pois, is_prefetch_running, last_prefetch_error, normalize_poi_cover,
};
use crate::regions::Regions;
use anyhow::Result;
use chrono::Local;
use sha2::{Digest, Sha256};

/// Daily recommendation only needs a small pool. Prefetch on that path
/// stops once the candidate set exceeds this many primary POIs.
pub const DAILY_PREFETCH_ENOUGH_POIS: usize = 10;

pub fn daily_candidate_pool_enough(count: usize) -> bool {
    count > DAILY_PREFETCH_ENOUGH_POIS
}

pub fn daily_candidate_count(
    db: &Database,
    regions: &Regions,
    recommendation: &RecommendationConfig,
) -> Result<usize> {
    let city_codes = resolve_city_codes(regions, recommendation);
    let mut count = 0usize;
    for code in city_codes {
        count += filter_primary_pois(db.get_pois_by_city(&code)?).len();
        if daily_candidate_pool_enough(count) {
            return Ok(count);
        }
    }
    Ok(count)
}

pub fn resolve_city_codes(regions: &Regions, recommendation: &RecommendationConfig) -> Vec<String> {
    regions
        .city_codes_for_recommendation(&recommendation.provinces, &recommendation.cities)
        .into_iter()
        .map(|(_, _, city_code)| city_code)
        .collect()
}

pub fn region_snapshot(recommendation: &RecommendationConfig) -> Result<String> {
    Ok(serde_json::to_string(recommendation)?)
}

pub fn compute_daily_spot(
    db: &Database,
    regions: &Regions,
    recommendation: &RecommendationConfig,
    cache_only: bool,
) -> Result<DailySpotResponse> {
    let today = Local::now().format("%Y-%m-%d").to_string();

    if let Some(poi_id) = db.get_daily_poi_id(&today)? {
        if let Some(poi) = db.get_poi_by_id(&poi_id)? {
            return Ok(DailySpotResponse {
                status: "ready".into(),
                poi: Some(normalize_poi_cover(poi)),
                message: None,
            });
        }
    }

    let city_codes = resolve_city_codes(regions, recommendation);
    if city_codes.is_empty() {
        return Ok(DailySpotResponse {
            status: "no_region".into(),
            poi: None,
            message: Some("请先在设置中选择推荐区域".into()),
        });
    }

    let candidates = filter_primary_pois(db.get_pois_by_city_codes(&city_codes)?);
    if candidates.is_empty() {
        if cache_only {
            return Ok(DailySpotResponse {
                status: "error".into(),
                poi: None,
                message: Some(
                    "未填写高德 API Key，当前没有已缓存景点。填写 Key 后可在线拉取。".into(),
                ),
            });
        }
        if is_prefetch_running() {
            return Ok(DailySpotResponse {
                status: "loading".into(),
                poi: None,
                message: Some("正在加载景点数据…".into()),
            });
        }
        if let Some(err) = last_prefetch_error() {
            return Ok(DailySpotResponse {
                status: "error".into(),
                poi: None,
                message: Some(err),
            });
        }
        return Ok(DailySpotResponse {
            status: "error".into(),
            poi: None,
            message: Some("未能获取景点数据。请检查网络或高德 API Key 后重试。".into()),
        });
    }

    let snapshot = region_snapshot(recommendation)?;
    let index = deterministic_index(&today, &snapshot, candidates.len());
    let chosen = &candidates[index];
    db.set_daily_recommendation(&today, &chosen.poi_id, &snapshot)?;
    let poi = db
        .get_poi_by_id(&chosen.poi_id)?
        .unwrap_or_else(|| chosen.clone());

    Ok(DailySpotResponse {
        status: "ready".into(),
        poi: Some(normalize_poi_cover(poi)),
        message: None,
    })
}

pub fn try_lock_after_poi_fetch(
    db: &Database,
    regions: &Regions,
    recommendation: &RecommendationConfig,
) -> Result<Option<DailySpotResponse>> {
    let today = Local::now().format("%Y-%m-%d").to_string();
    if db.get_daily_poi_id(&today)?.is_some() {
        return Ok(None);
    }
    let response = compute_daily_spot(db, regions, recommendation, false)?;
    if response.status == "ready" {
        Ok(Some(response))
    } else {
        Ok(None)
    }
}

fn deterministic_index(date: &str, region_snapshot: &str, len: usize) -> usize {
    let mut hasher = Sha256::new();
    hasher.update(date.as_bytes());
    hasher.update(region_snapshot.as_bytes());
    let bytes = hasher.finalize();
    let mut value = 0u64;
    for b in bytes.iter().take(8) {
        value = (value << 8) | (*b as u64);
    }
    (value as usize) % len
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_prefetch_stops_once_pool_exceeds_ten() {
        assert!(!daily_candidate_pool_enough(0));
        assert!(!daily_candidate_pool_enough(10));
        assert!(daily_candidate_pool_enough(11));
    }
}
