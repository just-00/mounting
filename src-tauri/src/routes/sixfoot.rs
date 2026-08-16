use crate::models::NormalizedRoute;
use anyhow::{bail, Result};
use regex::Regex;
use reqwest::Client;
use scraper::{Html, Selector};
use std::time::Duration;

pub struct SixfootProvider;

impl SixfootProvider {
    pub fn id() -> &'static str {
        "sixfoot"
    }

    pub fn label() -> &'static str {
        "六只脚"
    }

    pub async fn search(client: &Client, keyword: &str) -> Result<Vec<NormalizedRoute>> {
        let url = format!(
            "https://www.foooooot.com/search/?c=trip&keyword={}",
            urlencoding::encode(keyword)
        );
        let html = client.get(&url).send().await?.text().await?;
        if is_blocked_page(&html) {
            bail!("六只脚搜索需要登录或页面不可用，暂时无法获取搜索结果");
        }
        parse_search_html(&html)
    }

    pub async fn detail(client: &Client, external_id: &str) -> Result<NormalizedRoute> {
        let url = format!("https://www.foooooot.com/trip/{external_id}/");
        let html = client.get(&url).send().await?.text().await?;
        if is_blocked_page(&html) {
            bail!("六只脚路线详情需要登录或页面不可用");
        }
        parse_detail_html(&html, external_id, &url)
    }
}

fn is_blocked_page(html: &str) -> bool {
    html.contains("登录 六只脚")
        || html.contains("404 not found")
        || html.contains("您要访问的页面不存在")
}

fn parse_search_html(html: &str) -> Result<Vec<NormalizedRoute>> {
    let document = Html::parse_document(html);
    let item_sel = Selector::parse(".trip-title a, .search-result a, a[href*='/trip/']").unwrap();
    let mut routes = Vec::new();

    for link in document.select(&item_sel).take(20) {
        let href = link.value().attr("href").unwrap_or("");
        if !href.contains("/trip/") {
            continue;
        }
        let title = link.text().collect::<String>().trim().to_string();
        if title.len() < 2 {
            continue;
        }
        let external_id = extract_trip_id(href).unwrap_or_default();
        if external_id.is_empty() {
            continue;
        }
        let source_url = if href.starts_with("http") {
            href.to_string()
        } else {
            format!("https://www.foooooot.com{href}")
        };
        if routes.iter().any(|r: &NormalizedRoute| r.external_id == external_id) {
            continue;
        }
        let container_text = link
            .parent()
            .and_then(|node| scraper::ElementRef::wrap(node))
            .map(|p| p.text().collect::<String>())
            .unwrap_or_default();
        routes.push(NormalizedRoute {
            id: format!("sixfoot:{external_id}"),
            provider: "sixfoot".into(),
            external_id,
            title,
            distance: extract_km(&container_text),
            elevation_gain: extract_elevation(&container_text),
            duration: extract_duration(&container_text),
            difficulty: None,
            cover_url: None,
            track_preview_url: None,
            source_url,
            popularity: extract_popularity(&container_text),
            favorited: false,
            visited: false,
            route_id: None,
        });
    }
    Ok(routes)
}

fn parse_detail_html(html: &str, external_id: &str, source_url: &str) -> Result<NormalizedRoute> {
    let document = Html::parse_document(html);
    let title_sel = Selector::parse("h1, .trip-title, title").unwrap();
    let img_sel = Selector::parse("img").unwrap();
    let title = document
        .select(&title_sel)
        .next()
        .map(|n| n.text().collect::<String>().trim().to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "六只脚路线".into());
    let text = document.root_element().text().collect::<String>();
    let track_preview_url = document
        .select(&img_sel)
        .filter_map(|img| img.value().attr("src").map(str::to_string))
        .find(|src| src.contains("track") || src.contains("map") || src.contains("static"));
    let cover_url = document
        .select(&img_sel)
        .filter_map(|img| img.value().attr("src").map(str::to_string))
        .next();

    Ok(NormalizedRoute {
        id: format!("sixfoot:{external_id}"),
        provider: "sixfoot".into(),
        external_id: external_id.into(),
        title,
        distance: extract_km(&text),
        elevation_gain: extract_elevation(&text),
        duration: extract_duration(&text),
        difficulty: None,
        cover_url,
        track_preview_url,
        source_url: source_url.into(),
        popularity: extract_popularity(&text),
        favorited: false,
        visited: false,
        route_id: None,
    })
}

fn extract_trip_id(href: &str) -> Option<String> {
    let re = Regex::new(r"/trip/(\d+)").ok()?;
    re.captures(href).map(|c| c[1].to_string())
}

fn extract_km(text: &str) -> Option<f64> {
    Regex::new(r"([\d.]+)\s*公里")
        .ok()?
        .captures(text)
        .and_then(|c| c[1].parse().ok())
        .or_else(|| Regex::new(r"([\d.]+)\s*km").ok()?.captures(text).and_then(|c| c[1].parse().ok()))
}

fn extract_elevation(text: &str) -> Option<f64> {
    Regex::new(r"累计爬升[:：]?\s*([\d.]+)")
        .ok()?
        .captures(text)
        .and_then(|c| c[1].parse().ok())
        .or_else(|| Regex::new(r"([\d.]+)\s*米").ok()?.captures(text).and_then(|c| c[1].parse().ok()))
}

fn extract_duration(text: &str) -> Option<String> {
    Regex::new(r"([\d.]+)\s*小时")
        .ok()?
        .captures(text)
        .map(|c| format!("{} 小时", &c[1]))
}

fn extract_popularity(text: &str) -> Option<i64> {
    Regex::new(r"(\d+)\s*浏览")
        .ok()?
        .captures(text)
        .and_then(|c| c[1].parse().ok())
}

pub fn client() -> Result<Client> {
    Ok(Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
        .build()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEARCH_HTML: &str = r#"
        <div class="search-result">
          <a class="trip-title" href="/trip/789012/">香山徒步</a>
          10.2 公里 累计爬升 500 米 3 小时 1200 浏览
        </div>
    "#;

    const DETAIL_HTML: &str = r#"
        <h1 class="trip-title">香山详情</h1>
        <img src="https://static.foooooot.com/cover.jpg" />
        <img src="https://static.foooooot.com/track/map.png" />
        全程 10.2 公里 累计爬升 500 米 用时 3 小时 8888 浏览
    "#;

    #[test]
    fn parse_search_html_extracts_route() {
        let routes = parse_search_html(SEARCH_HTML).unwrap();
        assert_eq!(routes.len(), 1);
        assert_eq!(routes[0].provider, "sixfoot");
        assert_eq!(routes[0].external_id, "789012");
        assert_eq!(routes[0].title, "香山徒步");
        assert_eq!(routes[0].distance, Some(10.2));
        assert_eq!(routes[0].elevation_gain, Some(500.0));
        assert_eq!(routes[0].popularity, Some(1200));
    }

    #[test]
    fn parse_detail_html_extracts_route() {
        let route = parse_detail_html(DETAIL_HTML, "789012", "https://www.foooooot.com/trip/789012/")
            .unwrap();
        assert_eq!(route.title, "香山详情");
        assert_eq!(route.distance, Some(10.2));
        assert_eq!(route.elevation_gain, Some(500.0));
        assert_eq!(route.popularity, Some(8888));
    }

    #[test]
    fn is_blocked_page_detects_login_wall() {
        assert!(is_blocked_page("<html>登录 六只脚</html>"));
        assert!(!is_blocked_page(SEARCH_HTML));
    }

    #[tokio::test]
    #[ignore = "需要联网，手动执行: cargo test sixfoot_live -- --ignored --nocapture"]
    async fn sixfoot_live_search() {
        let client = client().unwrap();
        let routes = SixfootProvider::search(&client, "武功山").await.unwrap();
        assert!(!routes.is_empty(), "六只脚搜索应返回结果");
    }
}
