import { invoke } from "@tauri-apps/api/core";
import type {
  AmapStatus,
  LlmStatus,
  AppConfig,
  DailySpotResponse,
  MediaRecord,
  NormalizedRoute,
  NoteRecord,
  PoiRecord,
  DistrictRef,
  RegionsData,
  ResolvedLocation,
  RouteDetail,
  RouteRecord,
  RouteSearchResponse,
  SetupStatus,
  SpotRecord,
  TwoBuluSessionStatus,
} from "./types";

export const api = {
  getSetupStatus: () => invoke<SetupStatus>("get_setup_status"),
  defaultStorageDirectory: () => invoke<string>("default_storage_directory"),
  pickStorageDirectory: () => invoke<string | null>("pick_storage_directory"),
  initializeStorage: (path: string) => invoke<AppConfig>("initialize_storage", { path }),
  getConfig: () => invoke<AppConfig>("get_config"),
  saveConfig: (config: AppConfig) => invoke<AppConfig>("save_config", { config }),
  checkAmapStatus: () => invoke<AmapStatus>("check_amap_status"),
  checkLlmStatus: () => invoke<LlmStatus>("check_llm_status"),
  completeOnboarding: (config: AppConfig) =>
    invoke<AppConfig>("complete_onboarding", { config }),
  getRegions: () => invoke<RegionsData>("get_regions"),
  getCachedRegions: () => invoke<RegionsData>("get_cached_regions"),
  locateCurrentProvince: (
    amapKey?: string,
    longitude?: number,
    latitude?: number,
    rawProvince?: string,
  ) => invoke<string>("locate_current_province", { amapKey, longitude, latitude, rawProvince }),
  getDeviceLocation: () =>
    invoke<{ longitude: number; latitude: number }>("get_device_location"),
  getPoisByCity: (cityCode: string) =>
    invoke<PoiRecord[]>("get_pois_by_city", { cityCode }),
  getPoisInBounds: (minLng: number, minLat: number, maxLng: number, maxLat: number) =>
    invoke<PoiRecord[]>("get_pois_in_bounds", { minLng, minLat, maxLng, maxLat }),
  getCityCenter: (cityCode: string) =>
    invoke<[number, number]>("get_city_center", { cityCode }),
  getCityDistricts: (cityCode: string) =>
    invoke<DistrictRef[]>("get_city_districts", { cityCode }),
  getDistrictStreets: (districtCode: string) =>
    invoke<DistrictRef[]>("get_district_streets", { districtCode }),
  resolveLocation: (longitude: number, latitude: number) =>
    invoke<ResolvedLocation>("resolve_location", { longitude, latitude }),
  ensureCityPoi: (
    cityCode: string,
    rebuild?: boolean,
    background?: boolean,
    districtCode?: string,
  ) => invoke<number>("ensure_city_poi", { cityCode, rebuild, background, districtCode }),
  ensurePoiPrefetch: () => invoke<boolean>("ensure_poi_prefetch"),
  startPoiPrefetch: () => invoke<void>("start_poi_prefetch"),
  getDailySpot: () => invoke<DailySpotResponse>("get_daily_spot"),
  searchRoutes: (keyword: string, forceRefresh?: boolean, page?: number, sortType?: string) =>
    invoke<RouteSearchResponse>("search_routes", { keyword, forceRefresh, page, sortType }),
  getRouteDetail: (
    provider: string,
    externalId: string,
    sourceUrl?: string,
    forceRefresh?: boolean,
  ) =>
    invoke<RouteDetail>("get_route_detail", {
      provider,
      externalId,
      sourceUrl,
      forceRefresh,
    }),
  toggleSpotFavorite: (poi: PoiRecord) =>
    invoke<boolean>("toggle_spot_favorite", { poi }),
  toggleSpotVisited: (poi: PoiRecord) =>
    invoke<boolean>("toggle_spot_visited", { poi }),
  toggleRouteFavorite: (route: NormalizedRoute) =>
    invoke<boolean>("toggle_route_favorite", { route }),
  toggleRouteVisited: (route: NormalizedRoute) =>
    invoke<boolean>("toggle_route_visited", { route }),
  getSpotRecords: (mode: "favorites" | "history") =>
    invoke<SpotRecord[]>("get_spot_records", { mode }),
  getRouteRecords: (mode: "favorites" | "history") =>
    invoke<RouteRecord[]>("get_route_records", { mode }),
  addNote: (entityType: string, entityId: string, content: string) =>
    invoke<NoteRecord>("add_note", { entityType, entityId, content }),
  getNotes: (entityType: string, entityId: string) =>
    invoke<NoteRecord[]>("get_notes", { entityType, entityId }),
  uploadSpotMedia: (spotId: string) =>
    invoke<MediaRecord>("upload_spot_media", { spotId }),
  uploadRouteMedia: (routeId: string) =>
    invoke<MediaRecord>("upload_route_media", { routeId }),
  getMedia: (entityType: string, entityId: string) =>
    invoke<MediaRecord[]>("get_media", { entityType, entityId }),
  getMediaAbsolutePath: (relative: string) =>
    invoke<string>("get_media_absolute_path", { relative }),
  clearRouteCache: () => invoke<void>("clear_route_cache"),
  changeStorageRoot: (path: string) =>
    invoke<AppConfig>("change_storage_root", { path }),
  getTwoBuluSessionStatus: () =>
    invoke<TwoBuluSessionStatus>("get_two_bulu_session_status"),
  importTwoBuluCookies: (cookieHeader: string) =>
    invoke<TwoBuluSessionStatus>("import_two_bulu_cookies", { cookieHeader }),
  llmChat: (requestId: string, messages: { role: string; content: string }[]) =>
    invoke<{ content: string }>("llm_chat", { requestId, messages }),
  resolveExploreCandidates: (request: {
    requestId: string;
    candidates: Array<{
      kind: string;
      name: string;
      city?: string;
      searchKeyword?: string;
      reason?: string;
    }>;
    cityCode?: string;
    cityName?: string;
    districtName?: string;
    streetName?: string;
    question?: string;
  }) =>
    invoke<{ requestId: string; names: string[]; emptyHint?: string | null }>(
      "resolve_explore_candidates",
      { request },
    ),
};

export function providerLabel(id: string): string {
  return id === "2bulu" ? "两步路" : id;
}
