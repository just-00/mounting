export interface TabConfig {
  id: string;
  label: string;
  enabled: boolean;
  order: number;
}

export interface RecommendationConfig {
  provinces: string[];
  cities: Record<string, string[]>;
}

export interface AmapStatus {
  reachable: boolean;
  reason: string | null;
}

export interface LlmStatus {
  reachable: boolean;
  reason: string | null;
}

export interface AppConfig {
  version: number;
  app_name: string;
  storage_root: string | null;
  amap_key: string;
  llm_api_key: string;
  llm_base_url: string;
  llm_model: string;
  onboarding_complete: boolean;
  tabs: TabConfig[];
  recommendation: RecommendationConfig;
  route_providers: Record<string, { enabled: boolean }>;
}

export interface CityRef {
  code: string;
  name: string;
}

export interface DistrictRef {
  code: string;
  name: string;
  center: [number, number];
}

export interface ResolvedLocation {
  province_name: string;
  city_code: string;
  city_name: string;
  district_code: string;
  district_name: string;
  street_name: string;
}

export interface ProvinceRef {
  code: string;
  name: string;
  cities: CityRef[];
}

export interface RegionsData {
  version: string;
  provinces: ProvinceRef[];
}

export interface PoiRecord {
  poi_id: string;
  name: string;
  city_code: string;
  city_name: string;
  province_name: string;
  latitude: number;
  longitude: number;
  address: string;
  types: string;
  cover_url: string;
  parent_id: string;
  scenic_level: string;
  rating: string;
  open_time: string;
  tel: string;
  website: string;
  district_code: string;
  district_name: string;
  favorited: boolean;
  visited: boolean;
  spot_id: string | null;
}

export interface DailySpotResponse {
  status: string;
  poi: PoiRecord | null;
  message: string | null;
}

export interface NormalizedRoute {
  id: string;
  provider: string;
  external_id: string;
  title: string;
  distance: number | null;
  elevation_gain: number | null;
  duration: string | null;
  difficulty: string | null;
  cover_url: string | null;
  track_preview_url: string | null;
  source_url: string;
  popularity: number | null;
  location: string | null;
  author: string | null;
  published_at: string | null;
  likes: number | null;
  collections: number | null;
  favorited: boolean;
  visited: boolean;
  route_id: string | null;
}

export interface RouteDetailStat {
  label: string;
  value: string;
}

export interface RouteWaypoint {
  name: string;
  distance: string | null;
  recorded_at: string | null;
  photo_url: string | null;
  kind: string | null;
}

export interface RouteDetail {
  route: NormalizedRoute;
  track_no: string | null;
  activity_type: string | null;
  moving_duration: string | null;
  avg_speed: string | null;
  max_elevation: string | null;
  description: string | null;
  tags: string[];
  photos: string[];
  stats: RouteDetailStat[];
  waypoints: RouteWaypoint[];
}

export interface RouteSearchResponse {
  routes: NormalizedRoute[];
  provider_errors: Record<string, string>;
  pagination?: Record<string, RoutePagination>;
}

export interface RoutePagination {
  page: number;
  total_pages: number;
  has_next: boolean;
  has_prev: boolean;
}

export interface TwoBuluSessionStatus {
  configured: boolean;
  updated_at: string | null;
  hint: string;
}

export interface SpotRecord {
  id: string;
  poi_id: string;
  name: string;
  city_name: string;
  province_name: string;
  cover_url: string;
  favorited: boolean;
  visited: boolean;
  visited_at: string | null;
  favorited_at: string | null;
}

export interface RouteRecord {
  id: string;
  provider: string;
  external_id: string;
  title: string;
  distance: number | null;
  elevation_gain: number | null;
  duration: string | null;
  difficulty: string | null;
  cover_url: string | null;
  track_preview_url: string | null;
  source_url: string;
  popularity: number | null;
  location: string | null;
  author: string | null;
  published_at: string | null;
  likes: number | null;
  collections: number | null;
  favorited: boolean;
  visited: boolean;
  visited_at: string | null;
  favorited_at: string | null;
}

export interface NoteRecord {
  id: string;
  entity_type: string;
  entity_id: string;
  content: string;
  created_at: string;
}

export interface MediaRecord {
  id: string;
  entity_type: string;
  entity_id: string;
  file_path: string;
  media_type: string;
  created_at: string;
}

export interface SetupStatus {
  onboarding_complete: boolean;
  storage_root: string | null;
}

export type MainView = "home" | "explore" | "routes" | "history" | "favorites" | "settings";
