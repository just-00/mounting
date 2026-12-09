use crate::models::{NormalizedRoute, RouteDetail};
use anyhow::{Context, Result};
use chrono::{DateTime, Duration, Utc};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration as WaitDuration, Instant};
use tauri::{AppHandle, Manager};

const SEARCH_HIT_TTL_DAYS: i64 = 15;
const SEARCH_MISS_TTL_DAYS: i64 = 1;
const DETAIL_TTL_DAYS: i64 = 15;
const ROUTE_IMAGE_MAX_EDGE: u32 = 480;
const ROUTE_IMAGE_JPEG_QUALITY: u8 = 72;
const ROUTE_IMAGE_HYDRATE_BUDGET: WaitDuration = WaitDuration::from_millis(2500);

static ROUTE_IMAGE_CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .timeout(WaitDuration::from_secs(8))
        .user_agent(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36",
        )
        .build()
        .expect("route image client")
});

#[derive(Clone)]
pub struct RouteCache {
    dir: PathBuf,
}

impl RouteCache {
    pub fn new(dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&dir);
        Self { dir }
    }

    fn hash_key(input: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(input.as_bytes());
        hex::encode(hasher.finalize())
    }

    fn search_key(provider: &str, keyword: &str, page: u32, sort_type: &str) -> String {
        if sort_type == "0" {
            format!("search:{provider}:{keyword}:p{page}")
        } else {
            format!("search:{provider}:{keyword}:p{page}:s{sort_type}")
        }
    }

    pub fn cache_path(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{}.json", Self::hash_key(key)))
    }

    pub fn read_search(
        &self,
        provider: &str,
        keyword: &str,
        page: u32,
        sort_type: &str,
    ) -> Result<Option<(Vec<NormalizedRoute>, crate::models::RoutePagination)>> {
        let key = Self::search_key(provider, keyword, page, sort_type);
        let path = self.cache_path(&key);
        if !path.exists() {
            return Ok(None);
        }
        let text = fs::read_to_string(&path).context("read route cache")?;
        let payload: CachePayload<SearchCacheEntry> = serde_json::from_str(&text)?;
        if Self::is_expired(&payload.expires_at) {
            let _ = fs::remove_file(path);
            return Ok(None);
        }
        Ok(Some((payload.data.routes, payload.data.pagination)))
    }

    pub fn write_search(
        &self,
        provider: &str,
        keyword: &str,
        page: u32,
        sort_type: &str,
        routes: &[NormalizedRoute],
        pagination: &crate::models::RoutePagination,
    ) -> Result<()> {
        let key = Self::search_key(provider, keyword, page, sort_type);
        let ttl_days = if routes.is_empty() {
            SEARCH_MISS_TTL_DAYS
        } else {
            SEARCH_HIT_TTL_DAYS
        };
        self.write(
            &key,
            &SearchCacheEntry {
                routes: routes.to_vec(),
                pagination: pagination.clone(),
            },
            ttl_days,
        )
    }

    #[allow(dead_code)]
    pub fn read_search_legacy(
        &self,
        provider: &str,
        keyword: &str,
    ) -> Result<Option<Vec<NormalizedRoute>>> {
        let key = format!("search:{provider}:{keyword}");
        let path = self.cache_path(&key);
        if !path.exists() {
            return Ok(None);
        }
        let text = fs::read_to_string(&path).context("read route cache")?;
        let payload: CachePayload<Vec<NormalizedRoute>> = serde_json::from_str(&text)?;
        if Self::is_expired(&payload.expires_at) {
            let _ = fs::remove_file(path);
            return Ok(None);
        }
        Ok(Some(payload.data))
    }

    #[allow(dead_code)]
    pub fn write_search_legacy(
        &self,
        provider: &str,
        keyword: &str,
        routes: &[NormalizedRoute],
    ) -> Result<()> {
        let key = format!("search:{provider}:{keyword}");
        let ttl_days = if routes.is_empty() {
            SEARCH_MISS_TTL_DAYS
        } else {
            SEARCH_HIT_TTL_DAYS
        };
        self.write(&key, routes, ttl_days)
    }

    pub fn read_detail(&self, provider: &str, external_id: &str) -> Result<Option<RouteDetail>> {
        let key = format!("detail:{provider}:{external_id}");
        let path = self.cache_path(&key);
        if !path.exists() {
            return Ok(None);
        }
        let text = fs::read_to_string(&path).context("read route detail cache")?;
        let Ok(payload) = serde_json::from_str::<CachePayload<RouteDetail>>(&text) else {
            let _ = fs::remove_file(path);
            return Ok(None);
        };
        if Self::is_expired(&payload.expires_at) {
            let _ = fs::remove_file(path);
            return Ok(None);
        }
        Ok(Some(payload.data))
    }

    pub fn write_detail(
        &self,
        provider: &str,
        external_id: &str,
        route: &RouteDetail,
    ) -> Result<()> {
        let key = format!("detail:{provider}:{external_id}");
        self.write(&key, route, DETAIL_TTL_DAYS)
    }

    fn write<T: serde::Serialize + ?Sized>(
        &self,
        key: &str,
        data: &T,
        ttl_days: i64,
    ) -> Result<()> {
        let fetched_at = Utc::now();
        let expires_at = fetched_at + Duration::days(ttl_days);
        let payload = CachePayload {
            fetched_at: fetched_at.to_rfc3339(),
            expires_at: expires_at.to_rfc3339(),
            data,
        };
        let path = self.cache_path(key);
        fs::write(path, serde_json::to_string_pretty(&payload)?).context("write route cache")?;
        Ok(())
    }

    fn is_expired(expires_at: &str) -> bool {
        DateTime::parse_from_rfc3339(expires_at)
            .map(|dt| dt.with_timezone(&Utc) < Utc::now())
            .unwrap_or(true)
    }

    pub fn clear_all(&self) -> Result<()> {
        if self.dir.exists() {
            for entry in fs::read_dir(&self.dir)? {
                let entry = entry?;
                let path = entry.path();
                if path.extension().and_then(|s| s.to_str()) == Some("json") {
                    fs::remove_file(path)?;
                }
            }
        }
        let images = self.images_dir();
        if images.exists() {
            let _ = fs::remove_dir_all(&images);
        }
        Ok(())
    }

    fn images_dir(&self) -> PathBuf {
        self.dir.join("images")
    }

    fn image_cache_path(&self, url: &str) -> PathBuf {
        self.images_dir()
            .join(format!("{}.jpg", Self::hash_key(url.trim())))
    }

    pub(crate) fn apply_local_images(&self, routes: &mut [NormalizedRoute]) {
        for route in routes {
            rewrite_option_url(&mut route.cover_url, |url| self.image_cache_path(url));
            rewrite_option_url(&mut route.track_preview_url, |url| {
                self.image_cache_path(url)
            });
        }
    }

    pub(crate) fn apply_cached_detail_images(&self, detail: &mut RouteDetail) {
        self.apply_local_images(std::slice::from_mut(&mut detail.route));
        for url in &mut detail.photos {
            rewrite_owned_url(url, |remote| self.image_cache_path(remote));
        }
        for point in &mut detail.waypoints {
            rewrite_option_url(&mut point.photo_url, |url| self.image_cache_path(url));
        }
    }

    pub async fn hydrate_route_images(&self, routes: &mut [NormalizedRoute]) {
        self.apply_local_images(routes);
        let missing = unique_missing_urls(
            routes.iter().flat_map(|route| {
                [
                    route.cover_url.as_deref().unwrap_or(""),
                    route.track_preview_url.as_deref().unwrap_or(""),
                ]
            }),
            |url| self.image_cache_path(url),
        );
        self.download_missing_images(missing).await;
        self.apply_local_images(routes);
    }

    pub async fn hydrate_detail_images(&self, detail: &mut RouteDetail) {
        self.hydrate_route_images(std::slice::from_mut(&mut detail.route))
            .await;
        let extra = detail.photos.iter().map(String::as_str).chain(
            detail
                .waypoints
                .iter()
                .filter_map(|point| point.photo_url.as_deref()),
        );
        let missing = unique_missing_urls(extra, |url| self.image_cache_path(url));
        self.download_missing_images(missing).await;
        for url in &mut detail.photos {
            rewrite_owned_url(url, |remote| self.image_cache_path(remote));
        }
        for point in &mut detail.waypoints {
            rewrite_option_url(&mut point.photo_url, |url| self.image_cache_path(url));
        }
    }

    async fn download_missing_images(&self, missing: Vec<String>) {
        if missing.is_empty() {
            return;
        }
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
        let pending = missing.len();
        for url in missing {
            let cache = self.clone();
            let tx = tx.clone();
            tauri::async_runtime::spawn(async move {
                let _ = cache.ensure_image(&url).await;
                let _ = tx.send(());
            });
        }
        drop(tx);

        let deadline = Instant::now() + ROUTE_IMAGE_HYDRATE_BUDGET;
        let mut finished = 0usize;
        while finished < pending {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match tokio::time::timeout(left, rx.recv()).await {
                Ok(Some(())) => finished += 1,
                Ok(None) | Err(_) => break,
            }
        }
    }

    async fn ensure_image(&self, url: &str) -> Option<PathBuf> {
        let dest = self.image_cache_path(url);
        if image_file_ready(&dest) {
            return Some(dest);
        }
        let bytes = ROUTE_IMAGE_CLIENT
            .get(url)
            .header("Referer", "https://www.2bulu.com/")
            .header(
                "Accept",
                "image/avif,image/webp,image/apng,image/*,*/*;q=0.8",
            )
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?
            .bytes()
            .await
            .ok()?;
        if bytes.len() < 32 {
            return None;
        }
        fs::create_dir_all(self.images_dir()).ok()?;
        let tmp = dest.with_extension("jpg.tmp");
        if write_route_thumb(&bytes, &tmp).is_err() {
            let _ = fs::remove_file(&tmp);
            return None;
        }
        fs::rename(&tmp, &dest).ok()?;
        Some(dest)
    }
}

fn is_remote_image_url(url: &str) -> bool {
    let url = url.trim();
    url.starts_with("https://") || url.starts_with("http://")
}

fn image_file_ready(path: &Path) -> bool {
    fs::metadata(path)
        .map(|meta| meta.is_file() && meta.len() > 32)
        .unwrap_or(false)
}

fn unique_missing_urls<'a, I, F>(urls: I, mut cache_path: F) -> Vec<String>
where
    I: IntoIterator<Item = &'a str>,
    F: FnMut(&str) -> PathBuf,
{
    let mut seen = HashSet::new();
    let mut missing = Vec::new();
    for url in urls {
        let url = url.trim();
        if !is_remote_image_url(url) || !seen.insert(url.to_string()) {
            continue;
        }
        if !image_file_ready(&cache_path(url)) {
            missing.push(url.to_string());
        }
    }
    missing
}

fn rewrite_option_url(slot: &mut Option<String>, cache_path: impl Fn(&str) -> PathBuf) {
    let Some(current) = slot.as_deref().map(str::trim).filter(|url| !url.is_empty()) else {
        return;
    };
    if let Some(path) = local_path_if_ready(current, cache_path) {
        *slot = Some(path);
    }
}

fn rewrite_owned_url(url: &mut String, cache_path: impl Fn(&str) -> PathBuf) {
    if let Some(path) = local_path_if_ready(url, cache_path) {
        *url = path;
    }
}

fn local_path_if_ready(url: &str, cache_path: impl Fn(&str) -> PathBuf) -> Option<String> {
    let url = url.trim();
    if !is_remote_image_url(url) {
        return None;
    }
    let path = cache_path(url);
    image_file_ready(&path).then(|| path.to_string_lossy().into_owned())
}

fn write_route_thumb(bytes: &[u8], dest: &Path) -> Result<()> {
    let image = image::load_from_memory(bytes).context("decode route image")?;
    let thumb = if image.width().max(image.height()) > ROUTE_IMAGE_MAX_EDGE {
        image.thumbnail(ROUTE_IMAGE_MAX_EDGE, ROUTE_IMAGE_MAX_EDGE)
    } else {
        image
    };
    let rgb = thumb.to_rgb8();
    let file = fs::File::create(dest).context("create route image")?;
    let mut encoder =
        image::codecs::jpeg::JpegEncoder::new_with_quality(file, ROUTE_IMAGE_JPEG_QUALITY);
    encoder
        .encode(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            image::ExtendedColorType::Rgb8,
        )
        .context("encode route jpeg")?;
    Ok(())
}

pub fn bundled_route_cache_dir(app: &AppHandle) -> PathBuf {
    let resource = app
        .path()
        .resource_dir()
        .ok()
        .map(|dir| dir.join("resources").join("route-cache"));
    if let Some(path) = resource.filter(|path| path.exists()) {
        return path;
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/route-cache")
}

pub fn seed_bundled_route_cache(app: &AppHandle, storage_root: &Path) -> Result<usize> {
    let copied = seed_route_cache_files(
        &bundled_route_cache_dir(app),
        &storage_root.join("cache").join("routes"),
    )?;
    if copied > 0 {
        eprintln!("[routes] seed route-cache files={copied}");
    }
    Ok(copied)
}

fn seed_route_cache_files(bundled: &Path, dest: &Path) -> Result<usize> {
    fs::create_dir_all(dest)?;
    if !bundled.exists() {
        return Ok(0);
    }
    let mut copied = 0usize;
    for entry in fs::read_dir(bundled)? {
        let path = entry?.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let Some(name) = path.file_name() else {
            continue;
        };
        if bundled_route_cache_expired(&path) {
            continue;
        }
        let target = dest.join(name);
        if target.exists() {
            continue;
        }
        fs::copy(&path, &target)?;
        copied += 1;
    }
    let bundled_images = bundled.join("images");
    let dest_images = dest.join("images");
    if bundled_images.is_dir() {
        fs::create_dir_all(&dest_images)?;
        for entry in fs::read_dir(&bundled_images)? {
            let path = entry?.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name() else {
                continue;
            };
            let target = dest_images.join(name);
            if target.exists() {
                continue;
            }
            fs::copy(&path, &target)?;
            copied += 1;
        }
    }
    Ok(copied)
}

fn bundled_route_cache_expired(path: &Path) -> bool {
    let Ok(text) = fs::read_to_string(path) else {
        return true;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return true;
    };
    value
        .get("expires_at")
        .and_then(|item| item.as_str())
        .map(RouteCache::is_expired)
        .unwrap_or(true)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SearchCacheEntry {
    routes: Vec<NormalizedRoute>,
    pagination: crate::models::RoutePagination,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct CachePayload<T> {
    fetched_at: String,
    expires_at: String,
    data: T,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::RoutePagination;

    fn empty_pagination() -> RoutePagination {
        RoutePagination {
            page: 1,
            total_pages: 1,
            has_next: false,
            has_prev: false,
        }
    }

    fn temp_dir(prefix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "{prefix}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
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

    #[test]
    fn empty_search_is_cached_for_one_day() {
        let dir = temp_dir("mounting-route-empty");
        let cache = RouteCache::new(dir.clone());
        cache
            .write_search(
                "2bulu",
                "没有这条线的公园",
                1,
                "0",
                &[],
                &empty_pagination(),
            )
            .unwrap();
        let cached = cache
            .read_search("2bulu", "没有这条线的公园", 1, "0")
            .unwrap()
            .expect("empty search should be a cache hit");
        assert!(cached.0.is_empty());
        assert!(!cached.1.has_next);

        let key = RouteCache::search_key("2bulu", "没有这条线的公园", 1, "0");
        let text = fs::read_to_string(cache.cache_path(&key)).unwrap();
        let payload: CachePayload<SearchCacheEntry> = serde_json::from_str(&text).unwrap();
        let fetched = DateTime::parse_from_rfc3339(&payload.fetched_at)
            .unwrap()
            .with_timezone(&Utc);
        let expires = DateTime::parse_from_rfc3339(&payload.expires_at)
            .unwrap()
            .with_timezone(&Utc);
        let hours = (expires - fetched).num_hours();
        assert!(
            (23..=25).contains(&hours),
            "empty search ttl should be about 1 day, got {hours}h"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn search_hits_keep_longer_ttl() {
        let dir = temp_dir("mounting-route-hit");
        let cache = RouteCache::new(dir.clone());
        cache
            .write_search(
                "2bulu",
                "花桥中央公园",
                1,
                "0",
                &[sample_route()],
                &empty_pagination(),
            )
            .unwrap();
        let key = RouteCache::search_key("2bulu", "花桥中央公园", 1, "0");
        let text = fs::read_to_string(cache.cache_path(&key)).unwrap();
        let payload: CachePayload<SearchCacheEntry> = serde_json::from_str(&text).unwrap();
        let fetched = DateTime::parse_from_rfc3339(&payload.fetched_at)
            .unwrap()
            .with_timezone(&Utc);
        let expires = DateTime::parse_from_rfc3339(&payload.expires_at)
            .unwrap()
            .with_timezone(&Utc);
        assert!((expires - fetched).num_days() >= 14);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn expired_empty_search_is_not_reused() {
        let dir = temp_dir("mounting-route-expired");
        let cache = RouteCache::new(dir.clone());
        cache
            .write_search("2bulu", "过期空结果", 1, "0", &[], &empty_pagination())
            .unwrap();
        let key = RouteCache::search_key("2bulu", "过期空结果", 1, "0");
        let path = cache.cache_path(&key);
        let mut payload: CachePayload<SearchCacheEntry> =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        payload.expires_at = (Utc::now() - Duration::hours(1)).to_rfc3339();
        fs::write(&path, serde_json::to_string_pretty(&payload).unwrap()).unwrap();
        assert!(cache
            .read_search("2bulu", "过期空结果", 1, "0")
            .unwrap()
            .is_none());
        assert!(!path.exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn seed_skips_expired_and_existing_route_cache() {
        let bundled = temp_dir("mounting-route-bundled");
        let dest = temp_dir("mounting-route-dest");
        let fresh = bundled.join("fresh.json");
        let stale = bundled.join("stale.json");
        let payload = CachePayload {
            fetched_at: Utc::now().to_rfc3339(),
            expires_at: (Utc::now() + Duration::days(1)).to_rfc3339(),
            data: SearchCacheEntry {
                routes: vec![],
                pagination: empty_pagination(),
            },
        };
        fs::write(&fresh, serde_json::to_string_pretty(&payload).unwrap()).unwrap();
        let mut expired = payload;
        expired.expires_at = (Utc::now() - Duration::hours(1)).to_rfc3339();
        fs::write(&stale, serde_json::to_string_pretty(&expired).unwrap()).unwrap();

        fs::create_dir_all(bundled.join("images")).unwrap();
        fs::write(bundled.join("images").join("cover.jpg"), vec![1u8; 40]).unwrap();
        assert_eq!(seed_route_cache_files(&bundled, &dest).unwrap(), 2);
        assert!(dest.join("fresh.json").exists());
        assert!(!dest.join("stale.json").exists());
        assert!(dest.join("images").join("cover.jpg").exists());
        assert_eq!(seed_route_cache_files(&bundled, &dest).unwrap(), 0);
        let _ = fs::remove_dir_all(bundled);
        let _ = fs::remove_dir_all(dest);
    }

    #[test]
    fn local_cover_file_replaces_remote_url() {
        let dir = temp_dir("mounting-route-img");
        let cache = RouteCache::new(dir.clone());
        let url = "https://down-files.2bulu.com/cover.jpg";
        let path = cache.image_cache_path(url);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, vec![0u8; 64]).unwrap();
        let mut routes = vec![sample_route()];
        routes[0].cover_url = Some(url.into());
        cache.apply_local_images(&mut routes);
        let expected = path.to_string_lossy().into_owned();
        assert_eq!(routes[0].cover_url.as_deref(), Some(expected.as_str()));
        let _ = fs::remove_dir_all(dir);
    }
}
