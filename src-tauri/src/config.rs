use crate::models::{AppConfig, TabConfig, RecommendationConfig, RouteProviderConfig};
use anyhow::{Context, Result};
use std::fs;
use std::path::{Path, PathBuf};

pub fn default_tabs() -> Vec<TabConfig> {
    vec![
        TabConfig {
            id: "explore".into(),
            label: "探索".into(),
            enabled: true,
            order: 1,
        },
        TabConfig {
            id: "routes".into(),
            label: "路线".into(),
            enabled: true,
            order: 2,
        },
        TabConfig {
            id: "history".into(),
            label: "历史".into(),
            enabled: true,
            order: 3,
        },
        TabConfig {
            id: "favorites".into(),
            label: "收藏".into(),
            enabled: true,
            order: 4,
        },
        TabConfig {
            id: "settings".into(),
            label: "设置".into(),
            enabled: true,
            order: 5,
        },
    ]
}

fn default_route_providers() -> std::collections::HashMap<String, RouteProviderConfig> {
    let mut map = std::collections::HashMap::new();
    map.insert("2bulu".into(), RouteProviderConfig { enabled: true });
    map
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: 1,
            app_name: "mounting".into(),
            storage_root: None,
            amap_key: String::new(),
            onboarding_complete: false,
            tabs: default_tabs(),
            recommendation: RecommendationConfig::default(),
            route_providers: default_route_providers(),
        }
    }
}

pub fn config_path(root: &Path) -> PathBuf {
    root.join("config.json")
}

pub fn load_config(root: &Path) -> Result<AppConfig> {
    let path = config_path(root);
    if !path.exists() {
        return Ok(AppConfig::default());
    }
    let text = fs::read_to_string(&path).context("read config")?;
    let mut config: AppConfig = serde_json::from_str(&text).context("parse config")?;
    config.amap_key = config.amap_key.trim().to_string();
    Ok(config)
}

pub fn save_config(root: &Path, config: &AppConfig) -> Result<()> {
    let path = config_path(root);
    let mut config = config.clone();
    config.amap_key = config.amap_key.trim().to_string();
    let text = serde_json::to_string_pretty(&config).context("serialize config")?;
    fs::write(path, text).context("write config")?;
    Ok(())
}

pub fn ensure_storage_layout(root: &Path) -> Result<()> {
    fs::create_dir_all(root.join("db"))?;
    fs::create_dir_all(root.join("media").join("spots"))?;
    fs::create_dir_all(root.join("media").join("routes"))?;
    fs::create_dir_all(root.join("cache").join("poi"))?;
    fs::create_dir_all(root.join("cache").join("routes"))?;
    fs::create_dir_all(root.join("cache").join("2bulu"))?;
    seed_two_bulu_cookies(root)?;
    Ok(())
}

fn seed_two_bulu_cookies(root: &Path) -> Result<()> {
    crate::routes::two_bulu::try_seed_cookies(root)
}

pub fn db_path(root: &Path) -> PathBuf {
    root.join("db").join("mounting.db")
}

pub fn media_root(root: &Path) -> PathBuf {
    root.join("media")
}

pub fn cache_root(root: &Path) -> PathBuf {
    root.join("cache")
}
