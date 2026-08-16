use crate::models::NormalizedRoute;
use anyhow::{bail, Result};
use regex::Regex;
use reqwest::Client;
use scraper::{Html, Selector};
use std::time::Duration;

const SEARCH_URL: &str = "https://www.2bulu.com/track/track_search_result.htm";
const SEARCH_PAGE_URL: &str = "https://www.2bulu.com/track/search.htm";
const SITE_ORIGIN: &str = "https://www.2bulu.com";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

pub struct TwoBuluProvider;

impl TwoBuluProvider {
    pub fn id() -> &'static str {
        "2bulu"
    }

    pub fn label() -> &'static str {
        "两步路"
    }

    pub async fn search(client: &Client, keyword: &str) -> Result<Vec<NormalizedRoute>> {
        warm_up_search_session(client, keyword).await?;
        let params = [
            ("areaId", ""),
            ("firstFindPageTime", ""),
            ("key", keyword),
            ("maxMileage", ""),
            ("minMileage", ""),
            ("pageNumber", "1"),
            ("parentId", ""),
            ("sortType", "0"),
            ("trackType", ""),
        ];
        let html = apply_ajax_headers(client.post(SEARCH_URL))
            .header("accept", "application/json, text/plain, */*")
            .header("accept-encoding", "gzip, deflate, br, zstd")
            .header("accept-language", "zh-CN,zh;q=0.9,ja;q=0.8")
            .header("cache-control", "no-cache")
            .header("connection", "keep-alive")
            .header("content-type", "application/json")
            .header("host", "www.2bulu.com")
            .header("origin", "https://www.2bulu.com")
            .header(
                "sec-ch-ua",
                "\"Not=A?Brand\";v=\"99\", \"Google Chrome\";v=\"151\", \"Chromium\";v=\"151\"",
            )
            .header("sec-ch-ua-mobile", "?0")
            .header("sec-ch-ua-platform", "\"Windows\"")
            .header("sec-fetch-dest", "empty")
            .header("sec-fetch-mode", "cors")
            .header("sec-fetch-site", "same-origin")
            .header(
                "user-agent",
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/151.0.0.0 Safari/537.36",
            )
            .header(
                "Referer",
                "https://www.2bulu.com/track/search-%25E8%25A5%25BF%25E6%25B9%2596.htm",
            )
            .header(
                "Cookie",
                "sl-session=YhacBhOZgmoD5HTMKphXkQ==; _c_WBKFRo=XkBBZK84515JT7vtCdQzjq7Lkx46KWpD7LdHHUIq; sl-challenge-server=cloud; sl_jwt_session=nYGo/VAJ4oQgDjztEqfgI52deQKPr0s/EX6fjdk8Kot+HWSvaX8ImqCFjO+504ym; Hm_lvt_bed4e06c9c336e6fec0b7611aeefdc73=1786857369,1786889160; HMACCOUNT=1ABC0D74F74A0646; SESSION=ZWRlMWM4ODMtNjc2OC00MDdlLTg4MWYtNTBjMzAxYTZlMzlh; Hm_lpvt_bed4e06c9c336e6fec0b7611aeefdc73=1786892440; sl_jwt_sign=IU7c+uK6HYdwP8qmElBk95aQmC6c7XD3GTIYiISY8Zc+TTWhahjWKHZr/0LF7PI0rnB061FgAhKULGPQCCrVrNFQ3alB83ifwscKH8LcCfVzEptGzvhtQV2DtZcYQh0d",
            )
            .form(&params)
            .send()
            .await?
            .text()
            .await?;
        println!("{}", html);
        if is_blocked_page(&html) {
            bail!("两步路启用了反爬验证，暂时无法获取搜索结果");
        }
        parse_search_html(&html)
    }

    pub async fn detail(client: &Client, external_id: &str) -> Result<NormalizedRoute> {
        let url = track_detail_url(external_id);
        let html = apply_document_headers(client.get(&url))
            .header("Referer", SEARCH_PAGE_URL)
            .header("Sec-Fetch-Site", "same-origin")
            .send()
            .await?
            .text()
            .await?;
        if is_blocked_page(&html) {
            bail!("两步路启用了反爬验证，暂时无法获取路线详情");
        }
        parse_detail_html(&html, external_id, &url)
    }
}

fn track_detail_url(external_id: &str) -> String {
    format!("{SITE_ORIGIN}/track/t-{external_id}.htm")
}

fn search_referer(keyword: &str) -> String {
    format!(
        "{SEARCH_PAGE_URL}?keyword={}",
        urlencoding::encode(keyword)
    )
}

async fn warm_up_search_session(client: &Client, keyword: &str) -> Result<()> {
    let _ = apply_document_headers(client.get(SEARCH_PAGE_URL))
        .header("Sec-Fetch-Site", "none")
        .send()
        .await?;
    let _ = apply_document_headers(client.get(search_referer(keyword)))
        .header("Referer", SEARCH_PAGE_URL)
        .header("Sec-Fetch-Site", "same-origin")
        .send()
        .await?;
    Ok(())
}

fn apply_browser_headers(builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    builder
        .header("Accept-Language", "zh-CN,zh;q=0.9,en-US;q=0.8,en;q=0.7")
        .header("Accept-Encoding", "gzip, deflate, br, zstd")
        .header("Cache-Control", "no-cache")
        .header("Connection", "keep-alive")
        .header("DNT", "1")
        .header(
            "sec-ch-ua",
            "\"Google Chrome\";v=\"131\", \"Chromium\";v=\"131\", \"Not_A Brand\";v=\"24\"",
        )
        .header("sec-ch-ua-mobile", "?0")
        .header("sec-ch-ua-platform", "\"Windows\"")
}

fn apply_document_headers(builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    apply_browser_headers(builder)
        .header(
            "Accept",
            "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,image/apng,*/*;q=0.8,application/signed-exchange;v=b3;q=0.7",
        )
        .header("Upgrade-Insecure-Requests", "1")
        .header("Sec-Fetch-Dest", "document")
        .header("Sec-Fetch-Mode", "navigate")
        .header("Sec-Fetch-User", "?1")
}

fn apply_ajax_headers(builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    apply_browser_headers(builder)
        .header("Accept", "text/html, */*; q=0.01")
        .header("Content-Type", "application/x-www-form-urlencoded; charset=UTF-8")
        .header("X-Requested-With", "XMLHttpRequest")
        .header("Sec-Fetch-Dest", "empty")
        .header("Sec-Fetch-Mode", "cors")
        .header("Sec-Fetch-Site", "same-origin")
}

fn is_blocked_page(html: &str) -> bool {
    html.contains("safeline")
        || html.contains("SafeLine")
        || html.contains("slg-bg")
        || html.contains("SafeLineChallenge")
}

fn parse_search_html(html: &str) -> Result<Vec<NormalizedRoute>> {
    let document = Html::parse_document(html);
    let item_sel = Selector::parse(".guiji_discription").unwrap();
    let link_sel = Selector::parse("a[href*='/track/t-']").unwrap();
    let name_sel = Selector::parse(".guiji_name").unwrap();
    let cover_sel = Selector::parse("img.guiji_pic").unwrap();
    let preview_sel = Selector::parse(".right_pic img").unwrap();
    let s1_sel = Selector::parse(".s1").unwrap();
    let s2_sel = Selector::parse(".s2").unwrap();
    let s4_sel = Selector::parse(".s4").unwrap();
    let mut routes = Vec::new();

    for item in document.select(&item_sel).take(20) {
        let Some(link) = item.select(&link_sel).next() else {
            continue;
        };
        let href = link.value().attr("href").unwrap_or("");
        let Some(external_id) = extract_track_id(href) else {
            continue;
        };
        let title = item
            .select(&name_sel)
            .next()
            .map(|n| normalize_title(&n.text().collect::<String>()))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| normalize_title(&link.text().collect::<String>()));
        if title.is_empty() {
            continue;
        }
        let source_url = if href.starts_with("http") {
            href.to_string()
        } else {
            format!("https://www.2bulu.com{href}")
        };
        let distance = item
            .select(&s1_sel)
            .next()
            .map(|n| n.text().collect::<String>())
            .and_then(|text| extract_km(&text));
        let elevation_gain = item
            .select(&s2_sel)
            .next()
            .and_then(|n| n.text().collect::<String>().trim().parse().ok());
        let popularity = item
            .select(&s4_sel)
            .next()
            .map(|n| n.text().collect::<String>())
            .and_then(|text| extract_downloads(&text));
        let cover_url = item
            .select(&cover_sel)
            .next()
            .and_then(|img| img.value().attr("src").map(str::to_string));
        let track_preview_url = item.select(&preview_sel).next().and_then(|img| {
            img.value()
                .attr("src")
                .map(str::to_string)
                .filter(|src| !src.contains("defaultTrack"))
        });
        routes.push(NormalizedRoute {
            id: format!("2bulu:{external_id}"),
            provider: "2bulu".into(),
            external_id,
            title,
            distance,
            elevation_gain,
            duration: None,
            difficulty: None,
            cover_url,
            track_preview_url,
            source_url,
            popularity,
            favorited: false,
            visited: false,
            route_id: None,
        });
    }

    Ok(routes)
}

fn parse_detail_html(html: &str, external_id: &str, source_url: &str) -> Result<NormalizedRoute> {
    let document = Html::parse_document(html);
    let title_sel = Selector::parse("h1, .track-title, .title").unwrap();
    let img_sel = Selector::parse("img").unwrap();
    let title = document
        .select(&title_sel)
        .next()
        .map(|n| n.text().collect::<String>().trim().to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "两步路路线".into());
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
        id: format!("2bulu:{external_id}"),
        provider: "2bulu".into(),
        external_id: external_id.into(),
        title,
        distance: extract_km(&text),
        elevation_gain: extract_elevation(&text),
        duration: extract_duration(&text),
        difficulty: extract_difficulty(&text),
        cover_url,
        track_preview_url,
        source_url: source_url.into(),
        popularity: extract_popularity(&text),
        favorited: false,
        visited: false,
        route_id: None,
    })
}

fn normalize_title(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join("")
}

fn extract_track_id(href: &str) -> Option<String> {
    Regex::new(r"/track/t[-_]([^./?]+)\.htm")
        .ok()?
        .captures(href)
        .map(|c| c[1].to_string())
}

fn extract_km(text: &str) -> Option<f64> {
    Regex::new(r"([\d.]+)\s*km")
        .ok()?
        .captures(text)
        .and_then(|c| c[1].parse().ok())
}

fn extract_downloads(text: &str) -> Option<i64> {
    Regex::new(r"下载\s*\((\d+)\)")
        .ok()?
        .captures(text)
        .and_then(|c| c[1].parse().ok())
}

fn extract_elevation(text: &str) -> Option<f64> {
    Regex::new(r"([\d.]+)\s*m")
        .ok()?
        .captures(text)
        .and_then(|c| c[1].parse().ok())
        .or_else(|| {
            Regex::new(r"爬升[:：]?\s*([\d.]+)")
                .ok()?
                .captures(text)
                .and_then(|c| c[1].parse().ok())
        })
}

fn extract_duration(text: &str) -> Option<String> {
    Regex::new(r"([\d.]+)\s*小时")
        .ok()?
        .captures(text)
        .map(|c| format!("{} 小时", &c[1]))
        .or_else(|| {
            Regex::new(r"([\d.]+)\s*h")
                .ok()?
                .captures(text)
                .map(|c| format!("{} 小时", &c[1]))
        })
}

fn extract_difficulty(text: &str) -> Option<String> {
    for level in ["简单", "中等", "困难", "极难", "轻松", "一般", "难"] {
        if text.contains(level) {
            return Some(level.into());
        }
    }
    None
}

fn extract_popularity(text: &str) -> Option<i64> {
    extract_downloads(text).or_else(|| {
        Regex::new(r"(\d+)\s*次")
            .ok()?
            .captures(text)
            .and_then(|c| c[1].parse().ok())
    })
}

pub fn client() -> Result<Client> {
    Ok(Client::builder()
        .timeout(Duration::from_secs(15))
        .cookie_store(true)
        .user_agent(USER_AGENT)
        .build()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEARCH_HTML: &str = r#"
        <div class="guiji_discription">
            <a target="_blank" href="/track/t-QQpomaG8c0fp%252FR2KBg5Tzw%253D%253D.htm">
                <img src="https://down-files.2bulu.com/f/d1?downParams=abc" class="guiji_pic">
            <p class="guiji_name">
                <span>【步行】</span>
                西湖爱心线
            </p>
            </a>
            <ul>
                <li>
                    <span class="s1">20.93 km</span>
                    <span class="s2">106</span>
                    <span class="s7">by 卡卡西· 2025-12-18</span>
                </li>
                <li>杭州 - 上城</li>
                <li>
                    <span class="s3">赞(8199)</span>
                    <span class="s4">下载(27993)</span>
                    <span class="s5">收藏(4764)</span>
                </li>
            </ul>
            <div class="right_pic">
                <a href="/track/t-QQpomaG8c0fp%252FR2KBg5Tzw%253D%253D.htm?tabType=2">
                    <img src="https://down-files.2bulu.com/f/d1?downParams=preview1">
                </a>
            </div>
        </div>
    "#;

    const DETAIL_HTML: &str = r#"
        <h1 class="track-title">武功山详情</h1>
        <img src="https://static.2bulu.com/cover.jpg" />
        <img src="https://static.2bulu.com/track/map.png" />
        距离 12.5 km 爬升 800m 用时 5 小时 难度 中等 下载(888)
    "#;

    #[test]
    fn parse_search_html_extracts_route() {
        let routes = parse_search_html(SEARCH_HTML).unwrap();
        assert_eq!(routes.len(), 1);
        assert_eq!(routes[0].provider, "2bulu");
        assert_eq!(
            routes[0].external_id,
            "QQpomaG8c0fp%252FR2KBg5Tzw%253D%253D"
        );
        assert_eq!(routes[0].title, "【步行】西湖爱心线");
        assert_eq!(routes[0].distance, Some(20.93));
        assert_eq!(routes[0].elevation_gain, Some(106.0));
        assert_eq!(routes[0].popularity, Some(27993));
        assert!(routes[0].cover_url.as_ref().unwrap().contains("down-files.2bulu.com"));
        assert!(routes[0]
            .track_preview_url
            .as_ref()
            .unwrap()
            .contains("preview1"));
        assert_eq!(
            routes[0].source_url,
            "https://www.2bulu.com/track/t-QQpomaG8c0fp%252FR2KBg5Tzw%253D%253D.htm"
        );
    }

    #[test]
    fn track_detail_url_builds_path() {
        assert_eq!(
            track_detail_url("QQpomaG8c0fp%252FR2KBg5Tzw%253D%253D"),
            "https://www.2bulu.com/track/t-QQpomaG8c0fp%252FR2KBg5Tzw%253D%253D.htm"
        );
    }

    #[test]
    fn parse_detail_html_extracts_route() {
        let route = parse_detail_html(
            DETAIL_HTML,
            "QQpomaG8c0fp%252FR2KBg5Tzw%253D%253D",
            "https://www.2bulu.com/track/t-QQpomaG8c0fp%252FR2KBg5Tzw%253D%253D.htm",
        )
        .unwrap();
        assert_eq!(route.title, "武功山详情");
        assert_eq!(route.distance, Some(12.5));
        assert_eq!(route.elevation_gain, Some(800.0));
        assert_eq!(route.difficulty.as_deref(), Some("中等"));
        assert_eq!(route.popularity, Some(888));
    }

    #[test]
    fn is_blocked_page_detects_waf() {
        assert!(is_blocked_page("<html><body>SafeLineChallenge</body></html>"));
        assert!(!is_blocked_page(SEARCH_HTML));
    }

    #[tokio::test]
    #[ignore = "需要联网，手动执行: cargo test two_bulu_live -- --ignored --nocapture"]
    async fn two_bulu_live_search() {
        let client = client().unwrap();
        let routes = TwoBuluProvider::search(&client, "西湖").await.unwrap();
        assert!(!routes.is_empty(), "两步路搜索应返回结果");
    }
}
