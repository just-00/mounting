use crate::config::{self, ensure_storage_layout};
use crate::db::Database;
use crate::models::AppConfig;
use crate::regions::Regions;
use anyhow::Result;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Manager};
use tokio_util::sync::CancellationToken;

pub struct QaSession {
    pub request_id: String,
    pub cancel: CancellationToken,
}

pub struct AppState {
    pub app: AppHandle,
    pub config: Mutex<AppConfig>,
    pub db: Mutex<Option<Database>>,
    pub regions: Regions,
    pub route_cache: Mutex<Option<crate::cache::RouteCache>>,
    pub qa_session: Mutex<Option<QaSession>>,
}

impl AppState {
    pub fn new(app: AppHandle) -> Result<Self> {
        let regions = Regions::load(&app)?;
        let mut config = AppConfig::default();
        let mut db = None;
        let mut route_cache = None;

        if let Some(root) = read_bootstrap(&app)? {
            if root.exists() {
                config = config::load_config(&root).unwrap_or_default();
                if config.storage_root.is_none() {
                    config.storage_root = Some(root.to_string_lossy().to_string());
                }
                let _ = config::ensure_storage_layout(&root);
                db = Database::open(&root).ok();
                if let Some(database) = db.as_ref() {
                    let _ = crate::poi::seed_bundled_poi_cache(&app, &root, database);
                }
                let _ = crate::cache::seed_bundled_route_cache(&app, &root);
                route_cache = Some(crate::cache::RouteCache::new(
                    root.join("cache").join("routes"),
                ));
            }
        }

        Ok(Self {
            app,
            config: Mutex::new(config),
            db: Mutex::new(db),
            regions,
            route_cache: Mutex::new(route_cache),
            qa_session: Mutex::new(None),
        })
    }

    pub fn begin_qa_request(&self, request_id: String) -> CancellationToken {
        let mut guard = self.qa_session.lock().unwrap();
        if let Some(prev) = guard.take() {
            prev.cancel.cancel();
        }
        let cancel = CancellationToken::new();
        *guard = Some(QaSession {
            request_id,
            cancel: cancel.clone(),
        });
        cancel
    }

    pub fn qa_token_if_current(&self, request_id: &str) -> Option<CancellationToken> {
        let guard = self.qa_session.lock().unwrap();
        guard
            .as_ref()
            .filter(|session| session.request_id == request_id)
            .map(|session| session.cancel.clone())
    }

    pub fn storage_root(&self) -> Result<PathBuf> {
        let config = self.config.lock().unwrap();
        config
            .storage_root
            .as_ref()
            .map(PathBuf::from)
            .ok_or_else(|| anyhow::anyhow!("storage root not configured"))
    }

    pub fn persist_bootstrap(&self, root: &Path) -> Result<()> {
        write_bootstrap(&self.app, root)
    }

    pub fn with_db<F, T>(&self, f: F) -> Result<T>
    where
        F: FnOnce(&Database) -> Result<T>,
    {
        let guard = self.db.lock().unwrap();
        let db = guard
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("database not initialized"))?;
        f(db)
    }

    pub fn with_config<F, T>(&self, f: F) -> Result<T>
    where
        F: FnOnce(&AppConfig) -> T,
    {
        let guard = self.config.lock().unwrap();
        Ok(f(&guard))
    }

    pub fn update_config(&self, mut config: AppConfig) -> Result<()> {
        let root = config
            .storage_root
            .as_ref()
            .map(PathBuf::from)
            .ok_or_else(|| anyhow::anyhow!("storage root not configured"))?;
        config::save_config(&root, &config)?;
        write_bootstrap(&self.app, &root)?;
        *self.config.lock().unwrap() = config;
        Ok(())
    }

    pub fn init_storage(&self, root: &Path, config: AppConfig) -> Result<()> {
        ensure_storage_layout(root)?;
        config::save_config(root, &config)?;
        write_bootstrap(&self.app, root)?;
        *self.config.lock().unwrap() = config;
        let database = Database::open(root)?;
        let _ = crate::poi::seed_bundled_poi_cache(&self.app, root, &database);
        let _ = crate::cache::seed_bundled_route_cache(&self.app, root);
        *self.db.lock().unwrap() = Some(database);
        *self.route_cache.lock().unwrap() = Some(crate::cache::RouteCache::new(
            root.join("cache").join("routes"),
        ));
        Ok(())
    }
}

fn bootstrap_path(app: &AppHandle) -> Result<PathBuf> {
    Ok(app.path().app_data_dir()?.join("bootstrap.json"))
}

fn read_bootstrap(app: &AppHandle) -> Result<Option<PathBuf>> {
    let path = bootstrap_path(app)?;
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(path)?;
    let value: serde_json::Value = serde_json::from_str(&text)?;
    Ok(value
        .get("storage_root")
        .and_then(|v| v.as_str())
        .map(PathBuf::from))
}

fn write_bootstrap(app: &AppHandle, root: &Path) -> Result<()> {
    let path = bootstrap_path(app)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(
        path,
        serde_json::to_string_pretty(&serde_json::json!({
            "storage_root": root.to_string_lossy()
        }))?,
    )?;
    Ok(())
}
