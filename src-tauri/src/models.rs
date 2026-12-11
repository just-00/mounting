use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TabConfig {
    pub id: String,
    pub label: String,
    pub enabled: bool,
    pub order: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RecommendationConfig {
    pub provinces: Vec<String>,
    pub cities: std::collections::HashMap<String, Vec<String>>,
}

impl Default for RecommendationConfig {
    fn default() -> Self {
        let provinces: Vec<String> = vec!["上海市".into(), "江苏省".into(), "浙江省".into()];
        let mut cities = std::collections::HashMap::new();
        for name in &provinces {
            cities.insert(name.clone(), vec!["全部".into()]);
        }
        Self { provinces, cities }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteProviderConfig {
    pub enabled: bool,
}

pub fn default_app_name() -> String {
    "走山".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub version: u32,
    #[serde(default = "default_app_name")]
    pub app_name: String,
    pub storage_root: Option<String>,
    pub amap_key: String,
    #[serde(default)]
    pub llm_api_key: String,
    #[serde(default)]
    pub llm_base_url: String,
    #[serde(default)]
    pub llm_model: String,
    pub onboarding_complete: bool,
    pub tabs: Vec<TabConfig>,
    pub recommendation: RecommendationConfig,
    pub route_providers: std::collections::HashMap<String, RouteProviderConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CityRef {
    pub code: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DistrictRef {
    pub code: String,
    pub name: String,
    pub center: [f64; 2],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedLocation {
    pub province_name: String,
    pub city_code: String,
    pub city_name: String,
    pub district_code: String,
    pub district_name: String,
    #[serde(default)]
    pub street_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProvinceRef {
    pub code: String,
    pub name: String,
    pub cities: Vec<CityRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegionsData {
    pub version: String,
    pub provinces: Vec<ProvinceRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AmapStatus {
    pub reachable: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LlmStatus {
    pub reachable: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PoiRecord {
    pub poi_id: String,
    pub name: String,
    pub city_code: String,
    pub city_name: String,
    pub province_name: String,
    pub latitude: f64,
    pub longitude: f64,
    pub address: String,
    pub types: String,
    pub cover_url: String,
    #[serde(default)]
    pub parent_id: String,
    #[serde(default)]
    pub scenic_level: String,
    #[serde(default)]
    pub rating: String,
    #[serde(default)]
    pub open_time: String,
    #[serde(default)]
    pub tel: String,
    #[serde(default)]
    pub website: String,
    #[serde(default)]
    pub district_code: String,
    #[serde(default)]
    pub district_name: String,
    #[serde(default)]
    pub favorited: bool,
    #[serde(default)]
    pub visited: bool,
    #[serde(default)]
    pub spot_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DailySpotResponse {
    pub status: String,
    pub poi: Option<PoiRecord>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NormalizedRoute {
    pub id: String,
    pub provider: String,
    pub external_id: String,
    pub title: String,
    pub distance: Option<f64>,
    pub elevation_gain: Option<f64>,
    pub duration: Option<String>,
    pub difficulty: Option<String>,
    pub cover_url: Option<String>,
    pub track_preview_url: Option<String>,
    pub source_url: String,
    pub popularity: Option<i64>,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub likes: Option<i64>,
    #[serde(default)]
    pub collections: Option<i64>,
    pub favorited: bool,
    pub visited: bool,
    pub route_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteDetailStat {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteWaypoint {
    pub name: String,
    #[serde(default)]
    pub distance: Option<String>,
    #[serde(default)]
    pub recorded_at: Option<String>,
    #[serde(default)]
    pub photo_url: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteDetail {
    pub route: NormalizedRoute,
    #[serde(default)]
    pub track_no: Option<String>,
    #[serde(default)]
    pub activity_type: Option<String>,
    #[serde(default)]
    pub moving_duration: Option<String>,
    #[serde(default)]
    pub avg_speed: Option<String>,
    #[serde(default)]
    pub max_elevation: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub photos: Vec<String>,
    #[serde(default)]
    pub stats: Vec<RouteDetailStat>,
    #[serde(default)]
    pub waypoints: Vec<RouteWaypoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteSearchResponse {
    pub routes: Vec<NormalizedRoute>,
    pub provider_errors: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub pagination: std::collections::HashMap<String, RoutePagination>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoutePagination {
    pub page: u32,
    pub total_pages: u32,
    pub has_next: bool,
    pub has_prev: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TwoBuluSessionStatus {
    pub configured: bool,
    pub updated_at: Option<String>,
    pub hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpotRecord {
    pub id: String,
    pub poi_id: String,
    pub name: String,
    pub city_name: String,
    pub province_name: String,
    pub cover_url: String,
    pub favorited: bool,
    pub visited: bool,
    pub visited_at: Option<String>,
    pub favorited_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteRecord {
    pub id: String,
    pub provider: String,
    pub external_id: String,
    pub title: String,
    pub distance: Option<f64>,
    pub elevation_gain: Option<f64>,
    pub duration: Option<String>,
    pub difficulty: Option<String>,
    pub cover_url: Option<String>,
    pub track_preview_url: Option<String>,
    pub source_url: String,
    pub popularity: Option<i64>,
    pub location: Option<String>,
    pub author: Option<String>,
    pub published_at: Option<String>,
    pub likes: Option<i64>,
    pub collections: Option<i64>,
    pub favorited: bool,
    pub visited: bool,
    pub visited_at: Option<String>,
    pub favorited_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoteRecord {
    pub id: String,
    pub entity_type: String,
    pub entity_id: String,
    pub content: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaRecord {
    pub id: String,
    pub entity_type: String,
    pub entity_id: String,
    pub file_path: String,
    pub media_type: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetupStatus {
    pub onboarding_complete: bool,
    pub storage_root: Option<String>,
}
