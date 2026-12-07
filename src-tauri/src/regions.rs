use crate::models::{ProvinceRef, RegionsData};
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

    pub fn match_province_name(&self, raw: &str) -> Option<String> {
        match_province_name(&self.data.provinces, raw)
    }
}

pub fn match_province_name(provinces: &[ProvinceRef], raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if let Some(p) = provinces.iter().find(|p| p.name == raw) {
        return Some(p.name.clone());
    }
    let key = normalize_admin_name(raw);
    if key.is_empty() {
        return None;
    }
    provinces
        .iter()
        .find(|p| normalize_admin_name(&p.name) == key)
        .map(|p| p.name.clone())
}

fn normalize_admin_name(name: &str) -> String {
    name.replace("维吾尔自治区", "")
        .replace("壮族自治区", "")
        .replace("回族自治区", "")
        .replace("特别行政区", "")
        .replace("自治区", "")
        .trim_end_matches('省')
        .trim_end_matches('市')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::ProvinceRef;

    fn provinces() -> Vec<ProvinceRef> {
        ["江苏省", "北京市", "内蒙古自治区", "广西壮族自治区"]
            .into_iter()
            .map(|name| ProvinceRef {
                code: String::new(),
                name: name.into(),
                cities: vec![],
            })
            .collect()
    }

    #[test]
    fn match_province_name_accepts_amap_aliases() {
        let list = provinces();
        assert_eq!(match_province_name(&list, "江苏省").as_deref(), Some("江苏省"));
        assert_eq!(match_province_name(&list, "江苏").as_deref(), Some("江苏省"));
        assert_eq!(match_province_name(&list, "北京市").as_deref(), Some("北京市"));
        assert_eq!(match_province_name(&list, "北京").as_deref(), Some("北京市"));
        assert_eq!(
            match_province_name(&list, "内蒙古自治区").as_deref(),
            Some("内蒙古自治区")
        );
        assert_eq!(match_province_name(&list, "内蒙古").as_deref(), Some("内蒙古自治区"));
        assert_eq!(
            match_province_name(&list, "广西壮族自治区").as_deref(),
            Some("广西壮族自治区")
        );
        assert_eq!(match_province_name(&list, "").as_deref(), None);
    }
}
