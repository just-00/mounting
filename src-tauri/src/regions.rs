use crate::models::{ProvinceRef, RegionsData};
use anyhow::{Context, Result};
use std::collections::HashSet;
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
        let path = if resource.exists() {
            resource
        } else {
            dev_path
        };
        let text =
            std::fs::read_to_string(&path).with_context(|| format!("read regions {:?}", path))?;
        let data: RegionsData = serde_json::from_str(&text).context("parse regions")?;
        Ok(Self { data })
    }

    pub fn data(&self) -> &RegionsData {
        &self.data
    }

    pub fn filtered_by_city_codes(&self, city_codes: &HashSet<String>) -> RegionsData {
        filter_regions_by_city_codes(&self.data, city_codes)
    }

    #[cfg(test)]
    pub fn from_test_data(data: RegionsData) -> Self {
        Self { data }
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
                    result.push((
                        province.code.clone(),
                        province.name.clone(),
                        city.code.clone(),
                    ));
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

    pub fn find_city_by_adcode(&self, adcode: &str) -> Option<(String, String, String)> {
        let mut candidates = Vec::new();
        if !adcode.is_empty() {
            candidates.push(adcode.to_string());
            if adcode.len() >= 4 {
                let prefecture = format!("{}00", &adcode[..4]);
                if prefecture != adcode {
                    candidates.push(prefecture);
                }
            }
            if adcode.len() >= 2 {
                let municipality = format!("{}0100", &adcode[..2]);
                if !candidates.iter().any(|code| code == &municipality) {
                    candidates.push(municipality);
                }
            }
        }
        for code in candidates {
            if let Some((province_name, city_name)) = self.find_city(&code) {
                return Some((province_name, code, city_name));
            }
        }
        None
    }

    pub fn find_city_by_name_hint(&self, hint: &str) -> Option<(String, String, String)> {
        let raw = hint.trim();
        if raw.is_empty() {
            return None;
        }
        let query = trim_city_suffix(raw);
        for province in &self.data.provinces {
            for city in &province.cities {
                if city.name == raw || trim_city_suffix(&city.name) == query {
                    return Some((province.name.clone(), city.code.clone(), city.name.clone()));
                }
            }
        }
        None
    }

    pub fn find_city_by_names(
        &self,
        province_name: &str,
        city_name: &str,
    ) -> Option<(String, String, String)> {
        let query_province = trim_city_suffix(province_name);
        let province = self.data.provinces.iter().find(|item| {
            item.name == province_name || trim_city_suffix(&item.name) == query_province
        })?;
        let query_city = if city_name.is_empty() {
            query_province
        } else {
            trim_city_suffix(city_name)
        };
        let city = province.cities.iter().find(|item| {
            item.name == city_name
                || item.name == province_name
                || trim_city_suffix(&item.name) == query_city
        })?;
        Some((province.name.clone(), city.code.clone(), city.name.clone()))
    }
}

pub fn filter_regions_by_city_codes(
    data: &RegionsData,
    city_codes: &HashSet<String>,
) -> RegionsData {
    let provinces = data
        .provinces
        .iter()
        .filter_map(|province| {
            let cities = province
                .cities
                .iter()
                .filter(|city| city_codes.contains(&city.code))
                .cloned()
                .collect::<Vec<_>>();
            if cities.is_empty() {
                None
            } else {
                Some(ProvinceRef {
                    code: province.code.clone(),
                    name: province.name.clone(),
                    cities,
                })
            }
        })
        .collect();
    RegionsData {
        version: data.version.clone(),
        provinces,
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

fn trim_city_suffix(name: &str) -> &str {
    name.trim_end_matches('市')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{CityRef, ProvinceRef, RegionsData};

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

    fn sample() -> Regions {
        Regions {
            data: RegionsData {
                version: "test".into(),
                provinces: vec![
                    ProvinceRef {
                        code: "110000".into(),
                        name: "北京市".into(),
                        cities: vec![CityRef {
                            code: "110100".into(),
                            name: "北京市".into(),
                        }],
                    },
                    ProvinceRef {
                        code: "440000".into(),
                        name: "广东省".into(),
                        cities: vec![
                            CityRef {
                                code: "440100".into(),
                                name: "广州市".into(),
                            },
                            CityRef {
                                code: "440300".into(),
                                name: "深圳市".into(),
                            },
                        ],
                    },
                ],
            },
        }
    }

    #[test]
    fn match_province_name_accepts_amap_aliases() {
        let list = provinces();
        assert_eq!(
            match_province_name(&list, "江苏省").as_deref(),
            Some("江苏省")
        );
        assert_eq!(
            match_province_name(&list, "江苏").as_deref(),
            Some("江苏省")
        );
        assert_eq!(
            match_province_name(&list, "北京市").as_deref(),
            Some("北京市")
        );
        assert_eq!(
            match_province_name(&list, "北京").as_deref(),
            Some("北京市")
        );
        assert_eq!(
            match_province_name(&list, "内蒙古自治区").as_deref(),
            Some("内蒙古自治区")
        );
        assert_eq!(
            match_province_name(&list, "内蒙古").as_deref(),
            Some("内蒙古自治区")
        );
        assert_eq!(
            match_province_name(&list, "广西壮族自治区").as_deref(),
            Some("广西壮族自治区")
        );
        assert_eq!(match_province_name(&list, "").as_deref(), None);
    }

    #[test]
    fn find_city_by_adcode_maps_district_to_prefecture() {
        let (province, code, name) = sample().find_city_by_adcode("440304").unwrap();
        assert_eq!(province, "广东省");
        assert_eq!(code, "440300");
        assert_eq!(name, "深圳市");
    }

    #[test]
    fn find_city_by_adcode_maps_municipality_district() {
        let (province, code, name) = sample().find_city_by_adcode("110108").unwrap();
        assert_eq!(province, "北京市");
        assert_eq!(code, "110100");
        assert_eq!(name, "北京市");
    }

    #[test]
    fn find_city_by_name_hint_matches_short_city() {
        let found = sample().find_city_by_name_hint("广州").unwrap();
        assert_eq!(found, ("广东省".into(), "440100".into(), "广州市".into()));
    }

    #[test]
    fn find_city_by_names_uses_province_when_city_empty() {
        let (province, code, name) = sample().find_city_by_names("北京市", "").unwrap();
        assert_eq!(province, "北京市");
        assert_eq!(code, "110100");
        assert_eq!(name, "北京市");
    }

    #[test]
    fn filter_regions_keeps_cached_cities_and_drops_empty_provinces() {
        let data = sample().data().clone();
        let mut codes = HashSet::new();
        codes.insert("440300".into());
        let filtered = filter_regions_by_city_codes(&data, &codes);
        assert_eq!(filtered.provinces.len(), 1);
        assert_eq!(filtered.provinces[0].name, "广东省");
        assert_eq!(filtered.provinces[0].cities.len(), 1);
        assert_eq!(filtered.provinces[0].cities[0].name, "深圳市");
    }

    #[test]
    fn filter_regions_empty_when_no_cached_cities() {
        let data = sample().data().clone();
        let filtered = filter_regions_by_city_codes(&data, &HashSet::new());
        assert!(filtered.provinces.is_empty());
    }
}
