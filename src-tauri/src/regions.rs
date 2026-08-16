use crate::models::RegionsData;
use anyhow::{Context, Result};
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

pub struct Regions {
    data: RegionsData,
}

impl Regions {
    pub fn load(app: &AppHandle) -> Result<Self> {
        let resource = app
            .path()
            .resource_dir()
            .context("resource dir")?
            .join("resources")
            .join("regions.json");
        let dev_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/regions.json");
        let path = if resource.exists() { resource } else { dev_path };
        let text = std::fs::read_to_string(&path).with_context(|| format!("read regions {:?}", path))?;
        let data: RegionsData = serde_json::from_str(&text).context("parse regions")?;
        Ok(Self { data })
    }

    pub fn data(&self) -> &RegionsData {
        &self.data
    }

    pub fn city_codes_for_recommendation(
        &self,
        provinces: &[String],
        cities_map: &std::collections::HashMap<String, Vec<String>>,
    ) -> Vec<(String, String, String)> {
        let mut result = Vec::new();
        for province in &self.data.provinces {
            if !provinces.contains(&province.name) {
                continue;
            }
            let selected = cities_map.get(&province.name);
            for city in &province.cities {
                let include = match selected {
                    None => true,
                    Some(list) if list.is_empty() || list.contains(&"全部".to_string()) => true,
                    Some(list) => list.contains(&city.name),
                };
                if include {
                    result.push((province.code.clone(), province.name.clone(), city.code.clone()));
                }
            }
        }
        result
    }

    pub fn find_city(&self, city_code: &str) -> Option<(String, String)> {
        for province in &self.data.provinces {
            for city in &province.cities {
                if city.code == city_code {
                    return Some((province.name.clone(), city.name.clone()));
                }
            }
        }
        None
    }
}
