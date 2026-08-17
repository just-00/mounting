use crate::models::NormalizedRoute;
use anyhow::{Context, Result};
use chrono::{DateTime, Duration, Utc};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::PathBuf;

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
        self.write(
            &key,
            &SearchCacheEntry {
                routes: routes.to_vec(),
                pagination: pagination.clone(),
            },
        )
    }

    #[allow(dead_code)]
    pub fn read_search_legacy(&self, provider: &str, keyword: &str) -> Result<Option<Vec<NormalizedRoute>>> {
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
    pub fn write_search_legacy(&self, provider: &str, keyword: &str, routes: &[NormalizedRoute]) -> Result<()> {
        let key = format!("search:{provider}:{keyword}");
        self.write(&key, routes)
    }

    pub fn read_detail(&self, provider: &str, external_id: &str) -> Result<Option<NormalizedRoute>> {
        let key = format!("detail:{provider}:{external_id}");
        let path = self.cache_path(&key);
        if !path.exists() {
            return Ok(None);
        }
        let text = fs::read_to_string(&path).context("read route detail cache")?;
        let payload: CachePayload<NormalizedRoute> = serde_json::from_str(&text)?;
        if Self::is_expired(&payload.expires_at) {
            let _ = fs::remove_file(path);
            return Ok(None);
        }
        Ok(Some(payload.data))
    }

    pub fn write_detail(&self, provider: &str, external_id: &str, route: &NormalizedRoute) -> Result<()> {
        let key = format!("detail:{provider}:{external_id}");
        self.write(&key, route)
    }

    fn write<T: serde::Serialize + ?Sized>(&self, key: &str, data: &T) -> Result<()> {
        let fetched_at = Utc::now();
        let expires_at = fetched_at + Duration::days(15);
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
                if entry.path().extension().and_then(|s| s.to_str()) == Some("json") {
                    fs::remove_file(entry.path())?;
                }
            }
        }
        Ok(())
    }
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
