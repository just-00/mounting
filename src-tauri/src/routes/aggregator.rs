use crate::cache::RouteCache;
use crate::db::Database;
use crate::models::{NormalizedRoute, RouteSearchResponse};
use crate::routes::sixfoot::SixfootProvider;
use crate::routes::two_bulu::TwoBuluProvider;
use crate::routes::{sixfoot, two_bulu};
use anyhow::Result;
use std::collections::HashMap;

pub async fn search_all(
    cache: &RouteCache,
    keyword: &str,
    providers: &HashMap<String, bool>,
    force_refresh: bool,
) -> Result<RouteSearchResponse> {
    let mut routes = Vec::new();
    let mut provider_errors = HashMap::new();

    if providers.get("2bulu").copied().unwrap_or(true) {
        match search_provider("2bulu", cache, keyword, force_refresh).await {
            Ok(mut list) => routes.append(&mut list),
            Err(err) => {
                provider_errors.insert("2bulu".into(), format!("两步路暂不可用: {err}"));
            }
        }
    }

    if providers.get("sixfoot").copied().unwrap_or(true) {
        match search_provider("sixfoot", cache, keyword, force_refresh).await {
            Ok(mut list) => routes.append(&mut list),
            Err(err) => {
                provider_errors.insert("sixfoot".into(), format!("六只脚暂不可用: {err}"));
            }
        }
    }

    routes.sort_by(|a, b| {
        b.popularity
            .unwrap_or(0)
            .cmp(&a.popularity.unwrap_or(0))
            .then_with(|| a.title.cmp(&b.title))
    });

    Ok(RouteSearchResponse {
        routes,
        provider_errors,
    })
}

pub fn enrich_search_response(db: &Database, response: &mut RouteSearchResponse) {
    enrich_routes(db, &mut response.routes);
}

pub async fn get_detail(
    cache: &RouteCache,
    provider: &str,
    external_id: &str,
    force_refresh: bool,
) -> Result<NormalizedRoute> {
    if !force_refresh {
        if let Some(cached) = cache.read_detail(provider, external_id)? {
            return Ok(cached);
        }
    }

    let route = if provider == "2bulu" {
        TwoBuluProvider::detail(&two_bulu::client()?, external_id).await?
    } else {
        SixfootProvider::detail(&sixfoot::client()?, external_id).await?
    };

    cache.write_detail(provider, external_id, &route)?;
    Ok(route)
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
) -> Result<Vec<NormalizedRoute>> {
    if !force_refresh {
        if let Some(cached) = cache.read_search(provider, keyword)? {
            return Ok(cached);
        }
    }

    let routes = if provider == "2bulu" {
        TwoBuluProvider::search(&two_bulu::client()?, keyword).await?
    } else {
        SixfootProvider::search(&sixfoot::client()?, keyword).await?
    };

    if !routes.is_empty() {
        cache.write_search(provider, keyword, &routes)?;
    }
    Ok(routes)
}

fn enrich_routes(db: &Database, routes: &mut [NormalizedRoute]) {
    for route in routes.iter_mut() {
        enrich_route(db, route);
    }
}
