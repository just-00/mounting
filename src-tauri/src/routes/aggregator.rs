use crate::cache::RouteCache;
use crate::db::Database;
use crate::models::{NormalizedRoute, RouteDetail, RoutePagination, RouteSearchResponse};
use crate::routes::two_bulu::TwoBuluProvider;
use anyhow::{bail, Result};
use std::collections::HashMap;

pub async fn search_all(
    cache: &RouteCache,
    keyword: &str,
    providers: &HashMap<String, bool>,
    force_refresh: bool,
    storage_root: &std::path::Path,
    page: u32,
    sort_type: &str,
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
        )
        .await
        {
            Ok((mut list, page_info)) => {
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
) -> Result<RouteDetail> {
    if !force_refresh {
        if let Some(mut cached) = cache.read_detail(provider, external_id)? {
            cache.hydrate_detail_images(&mut cached).await;
            return Ok(cached);
        }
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
) -> Result<(Vec<NormalizedRoute>, RoutePagination)> {
    if !force_refresh {
        if let Some((mut routes, pagination)) =
            cache.read_search(provider, keyword, page, sort_type)?
        {
            cache.hydrate_route_images(&mut routes).await;
            return Ok((routes, pagination));
        }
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

fn enrich_routes(db: &Database, routes: &mut [NormalizedRoute]) {
    for route in routes.iter_mut() {
        enrich_route(db, route);
    }
}
