use crate::cache::RouteCache;
use crate::db::Database;
use crate::models::{NormalizedRoute, RouteDetail, RoutePagination, RouteSearchResponse};
use crate::routes::two_bulu::TwoBuluProvider;
use anyhow::{bail, Result};
use std::collections::HashMap;

const CACHE_ONLY_SEARCH_HINT: &str = "未配置高德 API Key，仅显示已缓存路线";
const CACHE_ONLY_DETAIL_HINT: &str = "当前仅可查看已缓存的路线详情";

pub async fn search_all(
    cache: &RouteCache,
    keyword: &str,
    providers: &HashMap<String, bool>,
    force_refresh: bool,
    storage_root: &std::path::Path,
    page: u32,
    sort_type: &str,
    cache_only: bool,
) -> Result<RouteSearchResponse> {
    let mut routes = Vec::new();
    let mut provider_errors = HashMap::new();
    let mut pagination = HashMap::new();
    let sort_type = crate::routes::two_bulu::normalize_sort_type(sort_type);
    let provider_id = TwoBuluProvider::id();

    if providers.get(provider_id).copied().unwrap_or(true) {
        match search_provider(
            provider_id,
            cache,
            keyword,
            force_refresh,
            storage_root,
            page,
            sort_type,
            cache_only,
        )
        .await
        {
            Ok((mut list, page_info)) => {
                if cache_only && list.is_empty() {
                    provider_errors.insert(provider_id.into(), CACHE_ONLY_SEARCH_HINT.into());
                }
                routes.append(&mut list);
                pagination.insert(provider_id.into(), page_info);
            }
            Err(err) => {
                provider_errors.insert(
                    provider_id.into(),
                    format!("{}暂不可用: {err}", TwoBuluProvider::label()),
                );
            }
        }
    }

    Ok(RouteSearchResponse {
        routes,
        provider_errors,
        pagination,
    })
}

pub fn enrich_search_response(db: &Database, response: &mut RouteSearchResponse) {
    enrich_routes(db, &mut response.routes);
}

pub async fn get_detail(
    cache: &RouteCache,
    provider: &str,
    external_id: &str,
    source_url: Option<&str>,
    force_refresh: bool,
    storage_root: &std::path::Path,
    cache_only: bool,
) -> Result<RouteDetail> {
    let force_refresh = force_refresh && !cache_only;
    if !force_refresh {
        if let Some(mut cached) = cache.read_detail(provider, external_id)? {
            if cache_only {
                cache.apply_cached_detail_images(&mut cached);
            } else {
                cache.hydrate_detail_images(&mut cached).await;
            }
            return Ok(cached);
        }
    }

    if cache_only {
        bail!(CACHE_ONLY_DETAIL_HINT);
    }

    let mut detail = if provider == TwoBuluProvider::id() {
        TwoBuluProvider::detail(storage_root, external_id, source_url).await?
    } else {
        bail!("未知路线数据源: {provider}")
    };

    cache.write_detail(provider, external_id, &detail)?;
    cache.hydrate_detail_images(&mut detail).await;
    Ok(detail)
}

pub fn enrich_detail(db: &Database, detail: &mut RouteDetail) {
    enrich_route(db, &mut detail.route);
}

pub fn enrich_route(db: &Database, route: &mut NormalizedRoute) {
    if let Ok(Some(record)) = db.get_route_by_provider(&route.provider, &route.external_id) {
        route.favorited = record.favorited;
        route.visited = record.visited;
        route.route_id = Some(record.id);
    }
}

async fn search_provider(
    provider: &str,
    cache: &RouteCache,
    keyword: &str,
    force_refresh: bool,
    storage_root: &std::path::Path,
    page: u32,
    sort_type: &str,
    cache_only: bool,
) -> Result<(Vec<NormalizedRoute>, RoutePagination)> {
    let force_refresh = force_refresh && !cache_only;
    if !force_refresh {
        if let Some((mut routes, pagination)) =
            cache.read_search(provider, keyword, page, sort_type)?
        {
            if cache_only {
                cache.apply_local_images(&mut routes);
            } else {
                cache.hydrate_route_images(&mut routes).await;
            }
            return Ok((routes, pagination));
        }
    }

    if cache_only {
        return Ok((Vec::new(), empty_pagination(page)));
    }

    let (mut routes, pagination) = if provider == TwoBuluProvider::id() {
        TwoBuluProvider::search(storage_root, keyword, page, sort_type).await?
    } else {
        bail!("未知路线数据源: {provider}")
    };

    cache.write_search(provider, keyword, page, sort_type, &routes, &pagination)?;
    cache.hydrate_route_images(&mut routes).await;
    Ok((routes, pagination))
}

fn empty_pagination(page: u32) -> RoutePagination {
    RoutePagination {
        page,
        total_pages: 1,
        has_next: false,
        has_prev: page > 1,
    }
}

fn enrich_routes(db: &Database, routes: &mut [NormalizedRoute]) {
    for route in routes.iter_mut() {
        enrich_route(db, route);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::RoutePagination;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    fn temp_dir(prefix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "{prefix}-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_route() -> NormalizedRoute {
        NormalizedRoute {
            id: "2bulu:abc".into(),
            provider: "2bulu".into(),
            external_id: "abc".into(),
            title: "花桥中央公园环线".into(),
            distance: Some(3.2),
            elevation_gain: None,
            duration: None,
            difficulty: None,
            cover_url: None,
            track_preview_url: None,
            source_url: "https://www.2bulu.com/track/t-abc.htm".into(),
            popularity: None,
            location: Some("昆山".into()),
            author: None,
            published_at: None,
            likes: None,
            collections: None,
            favorited: false,
            visited: false,
            route_id: None,
        }
    }

    fn enabled_providers() -> HashMap<String, bool> {
        let mut providers = HashMap::new();
        providers.insert(TwoBuluProvider::id().into(), true);
        providers
    }

    fn page_info() -> RoutePagination {
        RoutePagination {
            page: 1,
            total_pages: 1,
            has_next: false,
            has_prev: false,
        }
    }

    #[tokio::test]
    async fn cache_only_search_skips_network_on_miss() {
        let dir = temp_dir("mounting-cache-only-miss");
        let cache = RouteCache::new(dir.join("routes"));
        let started = Instant::now();
        let response = search_all(
            &cache,
            "不存在的关键词xyz",
            &enabled_providers(),
            true,
            &dir,
            1,
            "0",
            true,
        )
        .await
        .unwrap();
        assert!(response.routes.is_empty());
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "cache-only miss should not hit 两步路"
        );
        assert_eq!(
            response.provider_errors.get("2bulu").map(String::as_str),
            Some(CACHE_ONLY_SEARCH_HINT)
        );
    }

    #[tokio::test]
    async fn cache_only_search_returns_cached_hit() {
        let dir = temp_dir("mounting-cache-only-hit");
        let cache = RouteCache::new(dir.join("routes"));
        cache
            .write_search("2bulu", "花桥", 1, "0", &[sample_route()], &page_info())
            .unwrap();
        let response = search_all(
            &cache,
            "花桥",
            &enabled_providers(),
            true,
            &dir,
            1,
            "0",
            true,
        )
        .await
        .unwrap();
        assert_eq!(response.routes.len(), 1);
        assert_eq!(response.routes[0].title, "花桥中央公园环线");
        assert!(response.provider_errors.is_empty());
    }

    #[tokio::test]
    async fn cache_only_detail_errors_on_miss() {
        let dir = temp_dir("mounting-cache-only-detail");
        let cache = RouteCache::new(dir.join("routes"));
        let err = get_detail(&cache, "2bulu", "missing", None, true, &dir, true)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("已缓存"));
    }
}
