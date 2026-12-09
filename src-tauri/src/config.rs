use crate::models::{AppConfig, RecommendationConfig, RouteProviderConfig, TabConfig};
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
            app_name: crate::models::default_app_name(),
            storage_root: None,
            amap_key: String::new(),
            llm_api_key: String::new(),
            llm_base_url: String::new(),
            llm_model: String::new(),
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
    normalize_llm_config(&mut config);
    let renamed = normalize_app_name(&mut config);
    if renamed {
        let _ = save_config(root, &config);
    }
    Ok(config)
}

pub fn save_config(root: &Path, config: &AppConfig) -> Result<()> {
    let path = config_path(root);
    let mut config = config.clone();
    config.amap_key = config.amap_key.trim().to_string();
    normalize_llm_config(&mut config);
    normalize_app_name(&mut config);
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

fn is_legacy_default_app_name(name: &str) -> bool {
    let name = name.trim();
    name.is_empty()
        || name.eq_ignore_ascii_case("mounting")
        || name.eq_ignore_ascii_case("mouting")
}

fn normalize_app_name(config: &mut AppConfig) -> bool {
    if !is_legacy_default_app_name(&config.app_name) {
        return false;
    }
    config.app_name = crate::models::default_app_name();
    true
}

fn normalize_llm_config(config: &mut AppConfig) {
    config.llm_api_key = config.llm_api_key.trim().to_string();
    config.llm_base_url = config.llm_base_url.trim().to_string();
    config.llm_model = config.llm_model.trim().to_string();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_package_names_become_zhoushan() {
        for name in ["", "mounting", "mouting", "Mounting", " Mouting "] {
            let mut config = AppConfig::default();
            config.app_name = name.into();
            assert!(normalize_app_name(&mut config));
            assert_eq!(config.app_name, "走山");
        }
        let mut custom = AppConfig::default();
        custom.app_name = "山行".into();
        assert!(!normalize_app_name(&mut custom));
        assert_eq!(custom.app_name, "山行");
    }

    #[test]
    fn old_config_without_llm_base_url_still_parses() {
        let text = r#"{
            "version": 1,
            "app_name": "走山",
            "storage_root": null,
            "amap_key": "",
            "llm_api_key": "old-key",
            "llm_model": "glm-4.7-flash",
            "onboarding_complete": true,
            "tabs": [],
            "recommendation": { "provinces": [], "cities": {} },
            "route_providers": {}
        }"#;
        let config: AppConfig = serde_json::from_str(text).unwrap();
        assert_eq!(config.llm_api_key, "old-key");
        assert_eq!(config.llm_base_url, "");
        assert_eq!(config.llm_model, "glm-4.7-flash");
    }
}
