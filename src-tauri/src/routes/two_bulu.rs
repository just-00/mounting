use crate::models::{
    NormalizedRoute, RouteDetail, RouteDetailStat, RoutePagination, RouteWaypoint,
    TwoBuluSessionStatus,
};
use anyhow::{bail, Context, Result};
use regex::Regex;
use scraper::{Html, Selector};
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};

const SITE_ORIGIN: &str = "https://www.2bulu.com";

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

        let page_arg = page.max(1).to_string();
        let sort_arg = normalize_sort_type(sort_type).to_string();
        let payload = run_sidecar(
            storage_root,
            &[
                "search",
                "--page",
                &page_arg,
                "--sort-type",
                &sort_arg,
                keyword,
            ],
        )
        .await?;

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

    pub async fn detail(
        storage_root: &Path,
        external_id: &str,
        source_url: Option<&str>,
    ) -> Result<RouteDetail> {
        let url = absolute_track_url(source_url.unwrap_or(""), external_id);
        let payload = run_sidecar(storage_root, &["detail", &url]).await?;
        if payload.status == Some(403) || is_blocked_page(&payload.body) {
            bail!("两步路会话刷新失败，请在弹出的浏览器窗口完成验证后重试");
        }
        if is_login_required_page(&payload.body) {
            bail!("两步路详情需要登录，请重新导入 Cookie");
        }
        let status = payload.status.unwrap_or(0);
        if status != 200 {
            bail!("两步路详情失败: HTTP {status}");
        }
        parse_detail_html(&payload.body, external_id, &url)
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
    #[cfg(debug_assertions)]
    {
        let sign_dir = crate::config::crate_dir().join("../sign");
        vec![
            sign_dir.join("cookies.json"),
            sign_dir.join(".cookies.json"),
        ]
    }
    #[cfg(not(debug_assertions))]
    {
        Vec::new()
    }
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
    let has_jwt = cookies
        .iter()
        .any(|c| c.name == "sl_jwt_session" && !c.value.is_empty())
        && cookies
            .iter()
            .any(|c| c.name == "sl_jwt_sign" && !c.value.is_empty());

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
    let has_session = cookies
        .iter()
        .any(|c| c.name == "sl_jwt_session" && !c.value.is_empty());
    let has_sign = cookies
        .iter()
        .any(|c| c.name == "sl_jwt_sign" && !c.value.is_empty());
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

fn absolute_track_url(source_url: &str, external_id: &str) -> String {
    let trimmed = source_url.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else if trimmed.starts_with('/') {
        format!("{SITE_ORIGIN}{trimmed}")
    } else {
        track_detail_url(external_id)
    }
}

fn parse_sidecar_error(stdout: &str, stderr: &str) -> Option<String> {
    for text in [stdout, stderr] {
        for line in text
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with('{'))
        {
            if let Ok(payload) = serde_json::from_str::<SidecarSearchResponse>(line) {
                if !payload.ok {
                    return payload.error;
                }
            }
        }
    }
    None
}

async fn run_sidecar(storage_root: &Path, extra_args: &[&str]) -> Result<SidecarSearchResponse> {
    match run_sidecar_once(storage_root, extra_args).await {
        Ok(payload) => Ok(payload),
        Err(err) if is_retryable_sidecar_error(&err) => {
            eprintln!("[2bulu] sidecar failed after cookie refresh path, retrying once: {err}");
            run_sidecar_once(storage_root, extra_args).await
        }
        Err(err) => Err(err),
    }
}

fn is_retryable_sidecar_error(err: &anyhow::Error) -> bool {
    let message = err.to_string();
    message.contains("unreachable")
        || message.contains("RuntimeError")
        || message.contains("两步路签名失败")
}

async fn run_sidecar_once(
    storage_root: &Path,
    extra_args: &[&str],
) -> Result<SidecarSearchResponse> {
    ensure_cache_dir(storage_root)?;
    let script = sign_script_path()?;
    let cookies_dir = cache_dir(storage_root);
    let output = tokio::process::Command::new("node")
        .arg(&script)
        .args(extra_args)
        .arg("--json")
        .arg("--auto-refresh-cookies")
        .arg("--cookies-dir")
        .arg(&cookies_dir)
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
        .with_context(|| format!("解析两步路 sidecar 结果失败: {json_line}"))?;
    if !payload.ok {
        bail!(payload.error.unwrap_or_else(|| "两步路请求失败".into()));
    }
    Ok(payload)
}

fn sign_script_path() -> Result<PathBuf> {
    if let Ok(custom) = std::env::var("MOUNTING_SIGN_SCRIPT") {
        let path = PathBuf::from(custom);
        if path.exists() {
            return Ok(path);
        }
    }

    let script = crate::config::crate_dir().join("../sign/run.mjs");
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
        let title = parse_search_title(item, &name_sel, link);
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
        let track_preview_url = item
            .select(&preview_sel)
            .next()
            .or_else(|| {
                item.parent()
                    .and_then(scraper::ElementRef::wrap)
                    .and_then(|parent| parent.select(&preview_sel).next())
            })
            .and_then(|img| element_img_src(img).filter(|src| !src.contains("defaultTrack")));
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

fn parse_search_title(
    item: scraper::ElementRef<'_>,
    name_sel: &Selector,
    link: scraper::ElementRef<'_>,
) -> String {
    let name_el = item.select(name_sel).next();
    let title = pick_best_title([
        name_el.and_then(|el| attr_from_element(el, "title")),
        name_el.map(|el| normalize_title(&el.text().collect::<String>())),
        attr_from_element(link, "title"),
    ]);
    if title.is_empty() {
        normalize_title(&link.text().collect::<String>())
    } else {
        title
    }
}

fn parse_detail_title(document: &Html, activity_type: Option<&str>) -> String {
    let track_text = first_text(document, "#track_name");
    let combined = match (activity_type, track_text.as_deref()) {
        (Some(kind), Some(name)) if !name.contains(kind) => Some(format!("{kind}{name}")),
        (_, Some(name)) => Some(name.to_string()),
        (Some(kind), None) => Some(kind.to_string()),
        _ => None,
    };
    let title = pick_best_title([
        attr_value(document, "h2.tkd-caption p", "title").map(|text| match activity_type {
            Some(kind) if !text.contains(kind) => format!("{kind}{text}"),
            _ => text,
        }),
        first_text(document, "h2.tkd-caption p"),
        combined,
        track_text,
        attr_value(document, "#track_name", "title"),
        first_text(document, "h1, .track-title"),
    ]);
    if title.is_empty() {
        "两步路路线".into()
    } else {
        title
    }
}

fn pick_best_title<I>(candidates: I) -> String
where
    I: IntoIterator<Item = Option<String>>,
{
    let mut best: Option<String> = None;
    let mut best_rank = (false, false, 0usize);
    for candidate in candidates.into_iter().flatten() {
        let title = normalize_title(&candidate);
        if title.is_empty() {
            continue;
        }
        let rank = title_rank(&title);
        if best.as_deref() == Some(title.as_str()) {
            continue;
        }
        if best.is_none() || rank > best_rank {
            best_rank = rank;
            best = Some(title);
        }
    }
    best.unwrap_or_default()
}

fn title_rank(title: &str) -> (bool, bool, usize) {
    (
        looks_like_activity_type(title) || title.contains('【'),
        !is_datetime_like_title(title),
        title.chars().count(),
    )
}

fn looks_like_activity_type(text: &str) -> bool {
    let text = text.trim();
    text.starts_with('【') && text.contains('】')
}

fn is_datetime_like_title(title: &str) -> bool {
    let rest = Regex::new(r"^【[^】]*】")
        .ok()
        .map(|re| re.replace(title, "").into_owned())
        .unwrap_or_else(|| title.to_string());
    let compact: String = rest.chars().filter(|ch| !ch.is_whitespace()).collect();
    Regex::new(r"^\d{4}-\d{2}-\d{2}\d{1,2}:\d{2}(:\d{2})?$")
        .ok()
        .is_some_and(|re| re.is_match(&compact))
}

fn attr_from_element(el: scraper::ElementRef<'_>, attr: &str) -> Option<String> {
    el.value()
        .attr(attr)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string)
}

fn parse_detail_html(html: &str, external_id: &str, source_url: &str) -> Result<RouteDetail> {
    let document = Html::parse_document(html);
    let activity_type = first_text(&document, "h2.tkd-caption > p > span:not(#track_name)")
        .filter(|text| looks_like_activity_type(text))
        .or_else(|| {
            first_text(&document, "h2.tkd-caption span")
                .filter(|text| looks_like_activity_type(text))
        });
    let title = parse_detail_title(&document, activity_type.as_deref());
    let track_no = first_text(&document, ".track-number")
        .and_then(|text| {
            text.split('：')
                .nth(1)
                .map(str::trim)
                .map(ToString::to_string)
        })
        .or_else(|| {
            Regex::new(r"轨迹编号[:：]\s*(\d+)")
                .ok()?
                .captures(&document.root_element().text().collect::<String>())
                .map(|c| c[1].to_string())
        });
    let author =
        first_text(&document, ".user_show li").or_else(|| first_text(&document, ".user li"));
    let likes = first_text(
        &document,
        ".tkd-action a[onclick*='trackPraises'] span:last-child",
    )
    .and_then(|text| extract_paren_count(&text))
    .or_else(|| extract_labeled_count(&document.root_element().text().collect::<String>(), "赞"));
    let collections = first_text(&document, "#trackCollectCount")
        .and_then(|text| extract_paren_count(&text))
        .or_else(|| {
            extract_labeled_count(&document.root_element().text().collect::<String>(), "收藏")
        });
    let popularity = document
        .select(&Selector::parse(".tkd-action span").unwrap())
        .map(|n| n.text().collect::<String>())
        .find(|text| text.contains("下载"))
        .and_then(|text| extract_paren_count(&text))
        .or_else(|| extract_downloads(&document.root_element().text().collect::<String>()));

    let (distance, moving_duration, avg_speed, max_elevation, elevation_gain) =
        parse_jiben_stats(&document);
    let tags = document
        .select(&Selector::parse(".biaoqian a span, .biaoqian span").unwrap())
        .map(|n| normalize_spaces(&n.text().collect::<String>()))
        .filter(|text| !text.is_empty() && text != "标签:")
        .collect::<Vec<_>>();
    let description = parse_description(&document);
    let waypoints = parse_waypoints(&document);
    let track_preview_url = parse_track_preview(&document);
    let photos = parse_photos(&document, &waypoints);
    let cover_url = photos
        .iter()
        .find(|src| track_preview_url.as_ref() != Some(*src))
        .cloned();

    let mut stats = Vec::new();
    push_stat(&mut stats, "总里程", distance.map(|v| format!("{v} km")));
    push_stat(&mut stats, "运动耗时", moving_duration.clone());
    push_stat(&mut stats, "运动均速", avg_speed.clone());
    push_stat(&mut stats, "最高海拔", max_elevation.clone());
    push_stat(
        &mut stats,
        "累计爬升",
        elevation_gain.map(|v| format!("{v} m")),
    );
    push_stat(&mut stats, "轨迹编号", track_no.clone());
    push_stat(&mut stats, "作者", author.clone());
    push_stat(&mut stats, "赞", likes.map(|v| v.to_string()));
    push_stat(&mut stats, "收藏", collections.map(|v| v.to_string()));
    push_stat(&mut stats, "下载", popularity.map(|v| v.to_string()));
    push_stat(
        &mut stats,
        "标注点",
        parse_waypoint_count(&document, &waypoints).map(|count| count.to_string()),
    );

    let resolved_id = attr_value(&document, "#encryptTrackId", "value")
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| external_id.to_string());

    Ok(RouteDetail {
        route: NormalizedRoute {
            id: format!("2bulu:{resolved_id}"),
            provider: "2bulu".into(),
            external_id: resolved_id,
            title: normalize_title(&title),
            distance,
            elevation_gain,
            duration: moving_duration.clone(),
            difficulty: None,
            cover_url,
            track_preview_url,
            source_url: source_url.into(),
            popularity,
            location: None,
            author,
            published_at: waypoints.iter().find_map(|point| point.recorded_at.clone()),
            likes,
            collections,
            favorited: false,
            visited: false,
            route_id: None,
        },
        track_no,
        activity_type,
        moving_duration,
        avg_speed,
        max_elevation,
        description,
        tags,
        photos,
        stats,
        waypoints,
    })
}

fn push_stat(stats: &mut Vec<RouteDetailStat>, label: &str, value: Option<String>) {
    if let Some(value) = value.filter(|item| !item.trim().is_empty()) {
        stats.push(RouteDetailStat {
            label: label.into(),
            value,
        });
    }
}

fn first_text(document: &Html, selector: &str) -> Option<String> {
    let sel = Selector::parse(selector).ok()?;
    document
        .select(&sel)
        .map(|n| normalize_spaces(&n.text().collect::<String>()))
        .find(|text| !text.is_empty())
}

fn attr_value(document: &Html, selector: &str, attr: &str) -> Option<String> {
    let sel = Selector::parse(selector).ok()?;
    document
        .select(&sel)
        .find_map(|n| n.value().attr(attr).map(str::trim).map(ToString::to_string))
        .filter(|value| !value.is_empty())
}

fn parse_jiben_stats(
    document: &Html,
) -> (
    Option<f64>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<f64>,
) {
    let distance =
        first_text(document, ".jiben p.big").and_then(|text| extract_km(&format!("{text} km")));
    let mut moving_duration = None;
    let mut avg_speed = None;
    let mut max_elevation = None;
    let mut elevation_gain = None;
    let li_sel = Selector::parse(".jiben .guiji_num li").unwrap();
    for li in document.select(&li_sel) {
        let text = normalize_spaces(&li.text().collect::<String>());
        if let Some(value) = strip_label(&text, "运动耗时") {
            moving_duration = Some(value);
        } else if let Some(value) = strip_label(&text, "运动均速") {
            avg_speed = Some(value);
        } else if let Some(value) = strip_label(&text, "最高海拔") {
            max_elevation = Some(value);
        } else if let Some(value) = strip_label(&text, "累计爬升") {
            elevation_gain = extract_meters(&value);
        }
    }
    if moving_duration.is_none() {
        moving_duration = extract_duration(&document.root_element().text().collect::<String>());
    }
    if elevation_gain.is_none() {
        elevation_gain = extract_elevation(&document.root_element().text().collect::<String>());
    }
    (
        distance,
        moving_duration,
        avg_speed,
        max_elevation,
        elevation_gain,
    )
}

fn strip_label(text: &str, label: &str) -> Option<String> {
    if !text.contains(label) {
        return None;
    }
    let value = text.replace(label, "");
    non_empty(&value)
}

fn parse_description(document: &Html) -> Option<String> {
    let show = first_text(document, "#show_shuoming").unwrap_or_default();
    let hide = first_text(document, "#hide_shuoming").unwrap_or_default();
    let combined = format!("{show}{hide}");
    non_empty(&combined).or_else(|| first_text(document, ".shuoming"))
}

fn parse_waypoints(document: &Html) -> Vec<RouteWaypoint> {
    let point_sel = Selector::parse("#biaozhudian .point, .biaozhu_list .point").unwrap();
    let text_sel = Selector::parse("p.text").unwrap();
    let date_sel = Selector::parse("p.date").unwrap();
    let dist_sel = Selector::parse("a[href]").unwrap();
    let mut points = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for point in document.select(&point_sel) {
        let name = point
            .select(&text_sel)
            .next()
            .map(|n| normalize_spaces(&n.text().collect::<String>()))
            .filter(|text| !text.is_empty());
        let Some(name) = name else {
            continue;
        };
        let distance = point.select(&dist_sel).find_map(|a| {
            let class_name = a.value().attr("class").unwrap_or("");
            if class_name.contains("group_markImg") {
                return None;
            }
            non_empty(&a.text().collect::<String>())
        });
        let recorded_at = point
            .select(&date_sel)
            .next()
            .and_then(|n| non_empty(&n.text().collect::<String>()));
        let photo_url = point
            .select(&Selector::parse("a.group_markImg").unwrap())
            .find_map(|a| a.value().attr("href").map(str::to_string))
            .or_else(|| {
                point
                    .select(&Selector::parse("img").unwrap())
                    .find_map(element_img_src)
            })
            .filter(|src| {
                !src.starts_with("data:")
                    && !src.contains("/images/track/")
                    && !src.contains("visit_photo")
            });
        let class_name = point.value().attr("class").unwrap_or("");
        let ancestor_id = closest_element_id(point);
        let kind = if class_name.contains("point_end")
            || ancestor_id.as_deref() == Some("biaozhu_li_end")
        {
            Some("end".into())
        } else if ancestor_id.as_deref() == Some("biaozhu_li_start") {
            Some("start".into())
        } else {
            Some("point".into())
        };
        let key = format!(
            "{name}|{}|{}",
            distance.clone().unwrap_or_default(),
            recorded_at.clone().unwrap_or_default()
        );
        if !seen.insert(key) {
            continue;
        }
        points.push(RouteWaypoint {
            name,
            distance,
            recorded_at,
            photo_url,
            kind,
        });
    }
    points
}

fn parse_waypoint_count(document: &Html, waypoints: &[RouteWaypoint]) -> Option<i64> {
    if let Some(text) = first_text(document, ".biaozhu_title") {
        if let Some(count) = Regex::new(r"(\d+)\s*个标注点")
            .ok()
            .and_then(|re| re.captures(&text))
            .and_then(|cap| cap[1].parse().ok())
        {
            return Some(count);
        }
    }
    let markers = waypoints
        .iter()
        .filter(|point| point.kind.as_deref() == Some("point"))
        .count();
    if markers > 0 {
        Some(markers as i64)
    } else if waypoints.is_empty() {
        None
    } else {
        Some(waypoints.len() as i64)
    }
}

fn parse_track_preview(document: &Html) -> Option<String> {
    let sel = Selector::parse(".right_pic img, .track-map img").unwrap();
    document.select(&sel).find_map(|img| {
        element_img_src(img).filter(|src| is_content_photo(src) && !src.contains("defaultTrack"))
    })
}

fn parse_photos(document: &Html, waypoints: &[RouteWaypoint]) -> Vec<String> {
    let mut photos = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut push = |url: Option<String>| {
        let Some(url) = url.filter(|src| is_content_photo(src)) else {
            return;
        };
        if seen.insert(url.clone()) {
            photos.push(url);
        }
    };

    for point in waypoints {
        push(point.photo_url.clone());
    }

    let link_sel = Selector::parse("a.group_markImg, .biaozhu_pic a, .point_img_ok").unwrap();
    for link in document.select(&link_sel) {
        push(link.value().attr("href").map(str::to_string));
    }

    let img_sel = Selector::parse(
        "img.lazy_img, img.point_img_ok, .biaozhu_pic img, .guiji_pic, .right_pic img, .tkd-left-map img",
    )
    .unwrap();
    for img in document.select(&img_sel) {
        push(element_img_src(img));
    }

    photos
}

fn is_content_photo(src: &str) -> bool {
    let src = src.trim();
    !src.is_empty()
        && !src.starts_with("data:")
        && !src.contains("/images/track/")
        && !src.contains("/images/share/")
        && !src.contains("visit_photo")
        && !src.contains("qrCode")
        && !src.contains("amap")
        && !src.contains("highcharts")
}

fn closest_element_id(element: scraper::ElementRef<'_>) -> Option<String> {
    let mut node = element.parent();
    while let Some(parent) = node {
        if let Some(el) = scraper::ElementRef::wrap(parent) {
            if let Some(id) = el.value().id() {
                if !id.is_empty() {
                    return Some(id.to_string());
                }
            }
        }
        node = parent.parent();
    }
    None
}

fn extract_labeled_count(text: &str, label: &str) -> Option<i64> {
    Regex::new(&format!(r"{label}\s*[（(](\d+)[）)]"))
        .ok()?
        .captures(text)
        .and_then(|c| c[1].parse().ok())
}

fn extract_meters(text: &str) -> Option<f64> {
    Regex::new(r"([\d.]+)\s*m")
        .ok()?
        .captures(text)
        .and_then(|c| c[1].parse().ok())
        .or_else(|| text.split_whitespace().next()?.parse().ok())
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

    const DETAIL_HTML: &str = r##"
        <input type="hidden" id="encryptTrackId" value="QQpomaG8c0fp%252FR2KBg5Tzw%253D%253D">
        <h2 class="tkd-caption">
            <p title="武功山详情">
                <span>【步行】</span>
                <span id="track_name">武功山详情</span>
            </p>
        </h2>
        <div class="tkd-action">
            <span id="trackCollectCount">收藏(95)</span>
            <a onclick="trackPraises(this)"><span>赞(15)</span></a>
            <span>下载(603)</span>
        </div>
        <div class="tkd-left-map">
            <img src="https://down-files.2bulu.com/f/d1?downParams=trackmap">
        </div>
        <span class="track-number">轨迹编号：53034562</span>
        <div class="user">
            <a class="user_show"><ul><li>荒野-行者</li></ul></a>
        </div>
        <div class="jiben">
            <p class="big">12.5<span> km</span><br><span>总里程</span></p>
            <ul class="guiji_num">
                <li>05:12:<span>08</span><br><span>运动耗时</span></li>
                <li>2.35<span> km/h</span><br><span>运动均速</span></li>
                <li>714<span> m</span><br><span>最高海拔</span></li>
                <li>800<span> m</span><br><span>累计爬升</span></li>
            </ul>
        </div>
        <p class="biaoqian"><a href="#"><span>徒步</span></a></p>
        <div class="shuoming">
            <span id="show_shuoming">前半段说明</span>
            <span id="hide_shuoming">后半段补充。</span>
        </div>
        <div id="biaozhudian">
            <ul class="biaozhu_list">
                <li id="biaozhu_li_start">
                    <div class="point">
                        <p class="text">起点名</p>
                        <a href="#">0km</a>
                        <p class="date">2024-08-27 09:37:19</p>
                    </div>
                </li>
            </ul>
            <ul id="track_marker_div" class="biaozhu_list">
                <li>
                    <div class="point">
                        <p class="text">1. 徒步起点</p>
                        <a class="group_markImg" href="https://down-files.2bulu.com/photo1.jpg">
                            <img class="lazy_img" data-original="https://down-files.2bulu.com/thumb1.jpg">
                        </a>
                    </div>
                </li>
            </ul>
            <ul class="biaozhu_list">
                <li id="biaozhu_li_end">
                    <div class="point point_end">
                        <p class="text">终点名</p>
                        <a href="#">12.5km</a>
                        <p class="date">2024-08-29 16:53:27</p>
                    </div>
                </li>
            </ul>
        </div>
    "##;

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
        assert!(routes[0]
            .cover_url
            .as_ref()
            .unwrap()
            .contains("down-files.2bulu.com"));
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
    fn parse_search_html_prefers_full_track_name_over_time() {
        let html = r#"
            <div class="guiji_discription">
                <a target="_blank" href="/track/t-abc.htm" title="2025-07-26 17:03">
                    <img src="https://down-files.2bulu.com/cover.jpg" class="guiji_pic">
                    <p class="guiji_name" title="【摩托】2025-07-2617:03苏州相城区到昆山市">
                        <span>【摩托】</span>
                        2025-07-26 17:03
                    </p>
                </a>
                <ul>
                    <li><span class="s1">12 km</span></li>
                </ul>
            </div>
        "#;
        let routes = parse_search_html(html).unwrap();
        assert_eq!(routes[0].title, "【摩托】2025-07-2617:03苏州相城区到昆山市");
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
        let detail = parse_detail_html(
            DETAIL_HTML,
            "QQpomaG8c0fp%252FR2KBg5Tzw%253D%253D",
            "https://www.2bulu.com/track/t-QQpomaG8c0fp%252FR2KBg5Tzw%253D%253D.htm",
        )
        .unwrap();
        assert_eq!(detail.route.title, "【步行】武功山详情");
        assert_eq!(detail.route.distance, Some(12.5));
        assert_eq!(detail.route.elevation_gain, Some(800.0));
        assert_eq!(detail.route.popularity, Some(603));
        assert_eq!(detail.route.likes, Some(15));
        assert_eq!(detail.route.collections, Some(95));
        assert_eq!(detail.route.author.as_deref(), Some("荒野-行者"));
        assert_eq!(detail.track_no.as_deref(), Some("53034562"));
        assert_eq!(detail.moving_duration.as_deref(), Some("05:12:08"));
        assert_eq!(detail.avg_speed.as_deref(), Some("2.35 km/h"));
        assert_eq!(detail.max_elevation.as_deref(), Some("714 m"));
        assert_eq!(
            detail.description.as_deref(),
            Some("前半段说明后半段补充。")
        );
        assert_eq!(detail.tags, vec!["徒步"]);
        assert_eq!(
            detail
                .stats
                .iter()
                .find(|stat| stat.label == "标注点")
                .map(|stat| stat.value.as_str()),
            Some("1")
        );
        assert_eq!(detail.waypoints.len(), 3);
        assert_eq!(detail.waypoints[0].kind.as_deref(), Some("start"));
        assert_eq!(
            detail.waypoints[1].photo_url.as_deref(),
            Some("https://down-files.2bulu.com/photo1.jpg")
        );
        assert_eq!(detail.waypoints[2].kind.as_deref(), Some("end"));
        assert!(detail.photos.iter().any(|src| src.contains("photo1.jpg")));
        assert!(!detail.photos.is_empty());
        assert!(detail.route.track_preview_url.is_none());
    }

    #[test]
    fn parse_detail_html_uses_real_track_name_not_tooltip_time() {
        let html = r##"
            <h2 class="tkd-caption">
                <p title="【步行】2024-07-0217:37:15">
                    <span>【步行】</span>
                    <span id="track_name" title="2024-07-02 17:37:15">2024-07-0217:37:15</span>
                </p>
            </h2>
        "##;
        let detail =
            parse_detail_html(html, "abc", "https://www.2bulu.com/track/t-abc.htm").unwrap();
        assert_eq!(detail.route.title, "【步行】2024-07-0217:37:15");
        assert_eq!(detail.activity_type.as_deref(), Some("【步行】"));
    }

    #[test]
    fn parse_search_html_reads_sibling_track_preview() {
        let html = r#"
            <div class="wrap">
                <div class="guiji_discription">
                    <a target="_blank" href="/track/t-QQpomaG8c0fp%252FR2KBg5Tzw%253D%253D.htm">
                        <img src="https://down-files.2bulu.com/cover.jpg" class="guiji_pic">
                        <p class="guiji_name">西湖爱心线</p>
                    </a>
                    <ul>
                        <li><span class="s1">1 km</span></li>
                    </ul>
                </div>
                <div class="right_pic">
                    <img src="https://down-files.2bulu.com/track.jpg">
                </div>
            </div>
        "#;
        let routes = parse_search_html(html).unwrap();
        assert_eq!(routes.len(), 1);
        assert_eq!(
            routes[0].track_preview_url.as_deref(),
            Some("https://down-files.2bulu.com/track.jpg")
        );
    }

    #[test]
    fn absolute_track_url_accepts_relative_path() {
        assert_eq!(
            absolute_track_url(
                "/track/t-QQpomaG8c0fp%252FR2KBg5Tzw%253D%253D.htm",
                "ignored",
            ),
            "https://www.2bulu.com/track/t-QQpomaG8c0fp%252FR2KBg5Tzw%253D%253D.htm"
        );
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
        assert_eq!(
            extract_elevation("距离 12.5 km 爬升 800m 用时 5 小时"),
            Some(800.0)
        );
    }

    #[test]
    fn is_blocked_page_detects_waf() {
        assert!(is_blocked_page(
            "<html><body>SafeLineChallenge</body></html>"
        ));
        assert!(!is_blocked_page(SEARCH_HTML));
    }

    #[test]
    fn is_login_required_page_detects_login_prompt() {
        assert!(is_login_required_page("<p>请先登录！</p>"));
        assert!(!is_login_required_page(SEARCH_HTML));
    }

    #[test]
    fn retryable_sidecar_error_matches_wasm_trap() {
        assert!(is_retryable_sidecar_error(&anyhow::anyhow!("unreachable")));
        assert!(is_retryable_sidecar_error(&anyhow::anyhow!(
            "两步路签名失败，请重试搜索"
        )));
        assert!(!is_retryable_sidecar_error(&anyhow::anyhow!(
            "两步路搜索失败: HTTP 500"
        )));
    }

    #[tokio::test]
    #[ignore = "需要联网与 cookies.json，手动执行: cargo test two_bulu_live -- --ignored --nocapture"]
    async fn two_bulu_live_search() {
        let storage_root = std::env::var("MOUNTING_STORAGE_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../sign"));
        let routes = TwoBuluProvider::search(&storage_root, "西湖", 1, "0")
            .await
            .unwrap();
        assert!(!routes.0.is_empty(), "两步路搜索应返回结果");
    }
}
