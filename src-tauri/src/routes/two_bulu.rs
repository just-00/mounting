use crate::models::{NormalizedRoute, RoutePagination, TwoBuluSessionStatus};
use anyhow::{bail, Context, Result};
use regex::Regex;
use reqwest::Client;
use scraper::{Html, Selector};
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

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

    pub async fn search(
        storage_root: &Path,
        keyword: &str,
        page: u32,
        sort_type: &str,
    ) -> Result<(Vec<NormalizedRoute>, RoutePagination)> {
        ensure_cache_dir(storage_root)?;

        let script = sign_script_path()?;
        let cookies_dir = cache_dir(storage_root);
        let page_arg = page.max(1).to_string();
        let sort_arg = normalize_sort_type(sort_type).to_string();
        let output = tokio::process::Command::new("node")
            .arg(&script)
            .arg("search")
            .arg("--json")
            .arg("--auto-refresh-cookies")
            .arg("--cookies-dir")
            .arg(&cookies_dir)
            .arg("--page")
            .arg(&page_arg)
            .arg("--sort-type")
            .arg(&sort_arg)
            .arg(keyword)
            .output()
            .await
            .with_context(|| format!("启动 node 失败，请确认已安装 Node.js: {}", script.display()))?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !stderr.trim().is_empty() {
            eprintln!("[2bulu] {stderr}");
        }

        if !output.status.success() {
            let message = parse_sidecar_error(&stdout, &stderr)
                .unwrap_or_else(|| format!("node 退出码 {}", output.status.code().unwrap_or(-1)));
            bail!(message);
        }

        let json_line = stdout
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with('{'))
            .last()
            .unwrap_or(stdout.trim());

        let payload: SidecarSearchResponse = serde_json::from_str(json_line)
            .with_context(|| format!("解析两步路搜索结果失败: {json_line}"))?;

        if !payload.ok {
            bail!(payload.error.unwrap_or_else(|| "两步路搜索失败".into()));
        }

        if payload.status == Some(403) || is_blocked_page(&payload.body) {
            bail!("两步路会话刷新失败，请在弹出的浏览器窗口完成验证后重试");
        }

        if is_login_required_page(&payload.body) {
            bail!("两步路分页会话无效，请从第一页重新搜索");
        }

        let status = payload.status.unwrap_or(0);
        if status != 200 {
            bail!("两步路搜索失败: HTTP {status}");
        }

        let routes = parse_search_html(&payload.body)?;
        let pagination = payload
            .pagination
            .map(Into::into)
            .unwrap_or(RoutePagination {
                page,
                total_pages: page,
                has_next: false,
                has_prev: page > 1,
            });
        Ok((routes, pagination))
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

pub fn cache_dir(storage_root: &Path) -> PathBuf {
    storage_root.join("cache").join("2bulu")
}

pub fn normalize_sort_type(value: &str) -> &'static str {
    if value == "2" {
        "2"
    } else {
        "0"
    }
}

pub fn cookies_file(storage_root: &Path) -> PathBuf {
    cache_dir(storage_root).join("cookies.json")
}

pub fn ensure_cache_dir(storage_root: &Path) -> Result<PathBuf> {
    let dir = cache_dir(storage_root);
    fs::create_dir_all(&dir).context("create 2bulu cache dir")?;
    try_seed_cookies(storage_root)?;
    Ok(dir)
}

/// 若 App 数据目录尚无 cookie，尝试从开发目录 `sign/cookies.json` 复制。
pub fn try_seed_cookies(storage_root: &Path) -> Result<()> {
    let target = cookies_file(storage_root);
    if target.exists() {
        return Ok(());
    }
    for candidate in dev_cookie_candidates() {
        if candidate.exists() {
            fs::copy(&candidate, &target).with_context(|| {
                format!(
                    "copy dev cookies from {} to {}",
                    candidate.display(),
                    target.display()
                )
            })?;
            return Ok(());
        }
    }
    Ok(())
}

fn dev_cookie_candidates() -> Vec<PathBuf> {
    let sign_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../sign");
    vec![
        sign_dir.join("cookies.json"),
        sign_dir.join(".cookies.json"),
    ]
}

pub fn session_status(storage_root: &Path) -> Result<TwoBuluSessionStatus> {
    ensure_cache_dir(storage_root)?;
    let file = cookies_file(storage_root);
    if !file.exists() {
        return Ok(TwoBuluSessionStatus {
            configured: false,
            updated_at: None,
            hint: "未配置。请从浏览器 DevTools 复制 Cookie 并粘贴导入。".into(),
        });
    }

    let text = fs::read_to_string(&file).context("read 2bulu cookies")?;
    let cookies: Vec<CookieRecord> = serde_json::from_str(&text).context("parse 2bulu cookies")?;
    let has_jwt = cookies.iter().any(|c| c.name == "sl_jwt_session" && !c.value.is_empty())
        && cookies.iter().any(|c| c.name == "sl_jwt_sign" && !c.value.is_empty());

    let updated_at = fs::metadata(&file)
        .ok()
        .and_then(|meta| meta.modified().ok())
        .map(|time| {
            chrono::DateTime::<chrono::Local>::from(time)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        });

    Ok(TwoBuluSessionStatus {
        configured: has_jwt,
        updated_at,
        hint: if has_jwt {
            "已配置。搜索时会自动使用缓存 Cookie，并在响应 Set-Cookie 后更新。".into()
        } else {
            "Cookie 文件存在但缺少 sl_jwt_session / sl_jwt_sign，请重新导入。".into()
        },
    })
}

pub fn import_cookies_from_header(storage_root: &Path, header: &str) -> Result<()> {
    ensure_cache_dir(storage_root)?;
    let cookies = parse_cookie_header(header);
    if cookies.is_empty() {
        bail!("Cookie 字符串为空或格式无效");
    }
    let has_session = cookies.iter().any(|c| c.name == "sl_jwt_session" && !c.value.is_empty());
    let has_sign = cookies.iter().any(|c| c.name == "sl_jwt_sign" && !c.value.is_empty());
    if !has_session || !has_sign {
        bail!("Cookie 必须包含 sl_jwt_session 和 sl_jwt_sign");
    }
    let file = cookies_file(storage_root);
    let text = serde_json::to_string_pretty(&cookies).context("serialize cookies")?;
    fs::write(&file, text).context("write 2bulu cookies")?;
    Ok(())
}

fn track_detail_url(external_id: &str) -> String {
    format!("{SITE_ORIGIN}/track/t-{external_id}.htm")
}

fn parse_sidecar_error(stdout: &str, stderr: &str) -> Option<String> {
    for text in [stdout, stderr] {
        for line in text.lines().map(str::trim).filter(|line| line.starts_with('{')) {
            if let Ok(payload) = serde_json::from_str::<SidecarSearchResponse>(line) {
                if !payload.ok {
                    return payload.error;
                }
            }
        }
    }
    None
}

fn sign_script_path() -> Result<PathBuf> {
    if let Ok(custom) = std::env::var("MOUNTING_SIGN_SCRIPT") {
        let path = PathBuf::from(custom);
        if path.exists() {
            return Ok(path);
        }
    }

    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../sign/run.mjs");
    if script.exists() {
        return Ok(script);
    }

    bail!("找不到 sign/run.mjs，请确认项目 sign 目录存在");
}

fn parse_cookie_header(header: &str) -> Vec<CookieRecord> {
    header
        .split(';')
        .filter_map(|part| {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                return None;
            }
            let (name, value) = trimmed.split_once('=')?;
            let name = name.trim();
            let value = value.trim();
            if name.is_empty() {
                return None;
            }
            Some(CookieRecord {
                name: name.to_string(),
                value: value.to_string(),
                domain: "www.2bulu.com".into(),
                path: "/".into(),
            })
        })
        .collect()
}

#[derive(Debug, Deserialize)]
struct SidecarPagination {
    page: u32,
    total_pages: u32,
    has_next: bool,
    has_prev: bool,
}

impl From<SidecarPagination> for RoutePagination {
    fn from(value: SidecarPagination) -> Self {
        Self {
            page: value.page,
            total_pages: value.total_pages,
            has_next: value.has_next,
            has_prev: value.has_prev,
        }
    }
}

#[derive(Debug, Deserialize)]
struct SidecarSearchResponse {
    ok: bool,
    #[serde(default)]
    status: Option<u16>,
    #[serde(default)]
    body: String,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    pagination: Option<SidecarPagination>,
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct CookieRecord {
    name: String,
    value: String,
    domain: String,
    path: String,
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

fn is_blocked_page(html: &str) -> bool {
    html.contains("safeline")
        || html.contains("SafeLine")
        || html.contains("slg-bg")
        || html.contains("SafeLineChallenge")
}

fn is_login_required_page(html: &str) -> bool {
    html.contains("请先登录")
}

fn parse_search_html(html: &str) -> Result<Vec<NormalizedRoute>> {
    let document = Html::parse_document(html);
    let item_sel = Selector::parse(".guiji_discription").unwrap();
    let link_sel = Selector::parse("a[href*='/track/t-']").unwrap();
    let name_sel = Selector::parse(".guiji_name").unwrap();
    let cover_sel = Selector::parse("img.guiji_pic").unwrap();
    let preview_sel = Selector::parse(".right_pic img").unwrap();
    let s1_sel = Selector::parse(".s1").unwrap();
    let s3_sel = Selector::parse(".s3").unwrap();
    let s4_sel = Selector::parse(".s4").unwrap();
    let s5_sel = Selector::parse(".s5").unwrap();
    let s7_sel = Selector::parse(".s7").unwrap();
    let li_sel = Selector::parse("ul li").unwrap();
    let mut routes = Vec::new();

    for item in document.select(&item_sel) {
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
        let popularity = item
            .select(&s4_sel)
            .next()
            .map(|n| n.text().collect::<String>())
            .and_then(|text| extract_downloads(&text));
        let likes = item
            .select(&s3_sel)
            .next()
            .map(|n| n.text().collect::<String>())
            .and_then(|text| extract_paren_count(&text));
        let collections = item
            .select(&s5_sel)
            .next()
            .map(|n| n.text().collect::<String>())
            .and_then(|text| extract_paren_count(&text));
        let (author, published_at) = item
            .select(&s7_sel)
            .next()
            .map(|n| parse_author_meta(&n.text().collect::<String>()))
            .unwrap_or((None, None));
        let location = item.select(&li_sel).find_map(|li| {
            let has_stats =
                li.select(&s1_sel).next().is_some() || li.select(&s3_sel).next().is_some();
            if has_stats {
                return None;
            }
            let text = normalize_spaces(&li.text().collect::<String>());
            if text.is_empty() {
                None
            } else {
                Some(text)
            }
        });
        let cover_url = item.select(&cover_sel).next().and_then(element_img_src);
        let track_preview_url = item.select(&preview_sel).next().and_then(|img| {
            element_img_src(img).filter(|src| !src.contains("defaultTrack"))
        });
        routes.push(NormalizedRoute {
            id: format!("2bulu:{external_id}"),
            provider: "2bulu".into(),
            external_id,
            title,
            distance,
            elevation_gain: None,
            duration: None,
            difficulty: None,
            cover_url,
            track_preview_url,
            source_url,
            popularity,
            location,
            author,
            published_at,
            likes,
            collections,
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
        .filter_map(element_img_src)
        .find(|src| src.contains("track") || src.contains("map") || src.contains("static"));
    let cover_url = document.select(&img_sel).find_map(element_img_src);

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
        location: None,
        author: None,
        published_at: None,
        likes: None,
        collections: None,
        favorited: false,
        visited: false,
        route_id: None,
    })
}

fn element_img_src(img: scraper::ElementRef<'_>) -> Option<String> {
    ["data-src", "data-original", "src"]
        .into_iter()
        .find_map(|attr| img.value().attr(attr).map(str::to_string))
        .filter(|src| !src.is_empty() && !src.starts_with("data:"))
}

fn normalize_spaces(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn parse_author_meta(text: &str) -> (Option<String>, Option<String>) {
    let text = text
        .trim()
        .trim_start_matches("by")
        .trim_start_matches("By")
        .trim();
    let Some(re) = Regex::new(r"(\d{4}-\d{2}-\d{2})\s*$").ok() else {
        return (non_empty(text), None);
    };
    if let Some(cap) = re.captures(text) {
        let date = cap[1].to_string();
        let author = text[..cap.get(0).unwrap().start()]
            .trim()
            .trim_end_matches('·')
            .trim();
        let published_at = if date == "1970-01-01" {
            None
        } else {
            Some(date)
        };
        (non_empty(author), published_at)
    } else {
        (non_empty(text), None)
    }
}

fn non_empty(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        None
    } else {
        Some(text.to_string())
    }
}

fn extract_paren_count(text: &str) -> Option<i64> {
    Regex::new(r"[（(](\d+)[）)]")
        .ok()?
        .captures(text)
        .and_then(|c| c[1].parse().ok())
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
    const PATTERNS: [&str; 5] = [
        r"([\d.]+)\s*m\s*累计爬升",
        r"([\d.]+)\s*m\s*累积爬升",
        r"累计爬升[:：]?\s*([\d.]+)\s*m?",
        r"累积爬升[:：]?\s*([\d.]+)\s*m?",
        r"爬升[:：]?\s*([\d.]+)\s*m?",
    ];
    for pattern in PATTERNS {
        if let Some(value) = Regex::new(pattern)
            .ok()
            .and_then(|re| re.captures(text).and_then(|c| c[1].parse().ok()))
        {
            if value > 0.0 {
                return Some(value);
            }
        }
    }
    None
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
        assert_eq!(routes[0].elevation_gain, None);
        assert_eq!(routes[0].popularity, Some(27993));
        assert_eq!(routes[0].location.as_deref(), Some("杭州 - 上城"));
        assert_eq!(routes[0].author.as_deref(), Some("卡卡西"));
        assert_eq!(routes[0].published_at.as_deref(), Some("2025-12-18"));
        assert_eq!(routes[0].likes, Some(8199));
        assert_eq!(routes[0].collections, Some(4764));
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
    fn normalize_sort_type_keeps_supported_values() {
        assert_eq!(normalize_sort_type("0"), "0");
        assert_eq!(normalize_sort_type("2"), "2");
        assert_eq!(normalize_sort_type("1"), "0");
        assert_eq!(normalize_sort_type(""), "0");
    }

    #[test]
    fn parse_author_meta_drops_unix_epoch() {
        let (author, date) = parse_author_meta("by 叶一· 1970-01-01");
        assert_eq!(author.as_deref(), Some("叶一"));
        assert_eq!(date, None);
        let (_, ok) = parse_author_meta("by 卡卡西· 2025-12-18");
        assert_eq!(ok.as_deref(), Some("2025-12-18"));
    }

    #[test]
    fn extract_elevation_prefers_cumulative_climb() {
        let text = "07:47:12运动耗时 2.35 km/h运动均速 714 m最高海拔 1900 m累计爬升";
        assert_eq!(extract_elevation(text), Some(1900.0));
        assert_eq!(extract_elevation("距离 12.5 km 爬升 800m 用时 5 小时"), Some(800.0));
    }

    #[test]
    fn is_blocked_page_detects_waf() {
        assert!(is_blocked_page("<html><body>SafeLineChallenge</body></html>"));
        assert!(!is_blocked_page(SEARCH_HTML));
    }

    #[test]
    fn is_login_required_page_detects_login_prompt() {
        assert!(is_login_required_page("<p>请先登录！</p>"));
        assert!(!is_login_required_page(SEARCH_HTML));
    }

    #[tokio::test]
    #[ignore = "需要联网与 cookies.json，手动执行: cargo test two_bulu_live -- --ignored --nocapture"]
    async fn two_bulu_live_search() {
        let storage_root = std::env::var("MOUNTING_STORAGE_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../sign"));
        let routes = TwoBuluProvider::search(&storage_root, "西湖", 1, "0").await.unwrap();
        assert!(!routes.0.is_empty(), "两步路搜索应返回结果");
    }
}
