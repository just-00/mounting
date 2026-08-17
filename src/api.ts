import { invoke } from "@tauri-apps/api/core";
import type {
  AppConfig,
  DailySpotResponse,
  MediaRecord,
  NormalizedRoute,
  NoteRecord,
  PoiRecord,
  RegionsData,
  RouteRecord,
  RouteSearchResponse,
  SetupStatus,
  SpotRecord,
  TwoBuluSessionStatus,
} from "./types";

export const api = {
  getSetupStatus: () => invoke<SetupStatus>("get_setup_status"),
  pickStorageDirectory: () => invoke<string | null>("pick_storage_directory"),
  initializeStorage: (path: string) => invoke<AppConfig>("initialize_storage", { path }),
  getConfig: () => invoke<AppConfig>("get_config"),
  saveConfig: (config: AppConfig) => invoke<AppConfig>("save_config", { config }),
  completeOnboarding: (config: AppConfig) =>
    invoke<AppConfig>("complete_onboarding", { config }),
  getRegions: () => invoke<RegionsData>("get_regions"),
  getPoisByCity: (cityCode: string) =>
    invoke<PoiRecord[]>("get_pois_by_city", { cityCode }),
  getCityCenter: (cityCode: string) =>
    invoke<[number, number]>("get_city_center", { cityCode }),
  ensureCityPoi: (cityCode: string, rebuild?: boolean) =>
    invoke<number>("ensure_city_poi", { cityCode, rebuild }),
  ensurePoiPrefetch: () => invoke<boolean>("ensure_poi_prefetch"),
  startPoiPrefetch: () => invoke<void>("start_poi_prefetch"),
  getDailySpot: () => invoke<DailySpotResponse>("get_daily_spot"),
  searchRoutes: (keyword: string, forceRefresh?: boolean, page?: number) =>
    invoke<RouteSearchResponse>("search_routes", { keyword, forceRefresh, page }),
  getRouteDetail: (provider: string, externalId: string, forceRefresh?: boolean) =>
    invoke<NormalizedRoute>("get_route_detail", {
      provider,
      externalId,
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
  rebuildCityPoiCache: (cityCode: string) =>
    invoke<number>("rebuild_city_poi_cache", { cityCode }),
  changeStorageRoot: (path: string) =>
    invoke<AppConfig>("change_storage_root", { path }),
  getTwoBuluSessionStatus: () =>
    invoke<TwoBuluSessionStatus>("get_two_bulu_session_status"),
  importTwoBuluCookies: (cookieHeader: string) =>
    invoke<TwoBuluSessionStatus>("import_two_bulu_cookies", { cookieHeader }),
};

export function providerLabel(id: string): string {
  return id === "2bulu" ? "两步路" : id;
}
