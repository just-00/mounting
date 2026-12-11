import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, providerLabel } from "../api";
import { openExternalUrl } from "../openExternal";
import { AmapView, type MapViewBounds } from "../components/AmapView";
import { ExplorePoiItem } from "../components/ExplorePoiItem";
import { ExploreQaPanel } from "../components/ExploreQaPanel";
import { RouteCard } from "../components/RouteCard";
import { CacheOnlyHint, hasAmapKey } from "../components/CacheOnlyHint";
import { Toast } from "../components/Toast";
import { friendlyLocateError } from "../locateAttempts";
import {
  geolocationErrorMessage,
  isCoarseExploreLocation,
  readExploreCoordinates,
} from "../locateProvince";
import {
  classifyPoi,
  comparePoiPopularity,
  SPOT_KIND_OPTIONS,
  validPois,
  type SpotKind,
} from "../poiKind";
import { ROUTE_SORT_OPTIONS, type RouteSortType } from "../routeSort";
import type {
  AmapStatus,
  AppConfig,
  LlmStatus,
  DistrictRef,
  NormalizedRoute,
  PoiRecord,
  ProvinceRef,
  ResolvedLocation,
} from "../types";

interface Props {
  config: AppConfig;
  amapStatus: AmapStatus;
  llmStatus: LlmStatus;
  active?: boolean;
  focusPoi?: { poi: PoiRecord; token: number; mode?: "poi" | "place" } | null;
}

function uniqueTokens(tokens: string[]): string[] {
  return [...new Set(tokens.filter((token) => token.length >= 2))];
}

function splitPoiTels(value: string): string[] {
  return value
    .split(/[;；,，]/)
    .map((part) => part.trim())
    .filter(Boolean);
}

function splitOpenTimes(value: string): string[] {
  return value
    .split(/[;；]/)
    .map((part) => part.trim())
    .filter(Boolean);
}

function poiNameTokens(poi: PoiRecord): string[] {
  const shortName = poi.name
    .replace(/(自然保护区|保护区|国家森林公园|森林公园|公园|景区|风景区)$/u, "")
    .trim();
  return uniqueTokens([poi.name, shortName]);
}

function routeNameTokens(poi: PoiRecord): string[] {
  const shortName = poi.name
    .replace(/(自然保护区|保护区|国家森林公园|森林公园|公园|景区|风景区)$/u, "")
    .trim();
  const tokens = [poi.name];
  if (shortName.length >= 3) tokens.push(shortName);
  return uniqueTokens(tokens);
}

function buildRouteKeywords(poi: PoiRecord): string[] {
  return poiNameTokens(poi);
}

function placeTokens(name: string): string[] {
  const full = name.trim();
  if (!full) return [];
  const short = full.replace(/[市区县旗镇]$/u, "").trim();
  return uniqueTokens([full, short]);
}

function routeHaystack(route: NormalizedRoute): string {
  return `${route.location ?? ""} ${route.title}`;
}

function haystackHasAny(haystack: string, tokens: string[]): boolean {
  return tokens.some((token) => haystack.includes(token));
}

function filterRoutesForPoi(
  routes: NormalizedRoute[],
  poi: PoiRecord,
  place: { streetName: string; districtName: string; cityName: string },
): NormalizedRoute[] {
  const nameTokens = routeNameTokens(poi);
  const named = routes.filter((route) => {
    const haystack = routeHaystack(route);
    return haystack.trim().length > 0 && haystackHasAny(haystack, nameTokens);
  });
  const tiers = [
    placeTokens(place.streetName),
    placeTokens(place.districtName),
    placeTokens(place.cityName),
  ];
  for (const tokens of tiers) {
    if (!tokens.length) continue;
    const matched = named.filter((route) => haystackHasAny(routeHaystack(route), tokens));
    if (matched.length) return matched;
  }
  return [];
}

function coordsClose(a: [number, number], b: [number, number], meters = 80) {
  return distanceKm(a[0], a[1], b[0], b[1]) * 1000 <= meters;
}

function distanceKm(lng1: number, lat1: number, lng2: number, lat2: number) {
  const toRad = (value: number) => (value * Math.PI) / 180;
  const dLat = toRad(lat2 - lat1);
  const dLng = toRad(lng2 - lng1);
  const a =
    Math.sin(dLat / 2) ** 2 +
    Math.cos(toRad(lat1)) * Math.cos(toRad(lat2)) * Math.sin(dLng / 2) ** 2;
  return 6371 * 2 * Math.atan2(Math.sqrt(a), Math.sqrt(1 - a));
}

const CITY_POI_MAX_KM = 200;
const STREET_NEAR_KM = 8;
const DISTANCE_FILTER_OPTIONS = [
  { km: 0, label: "全部" },
  { km: 1, label: "1公里" },
  { km: 3, label: "3公里" },
  { km: 5, label: "5公里" },
  { km: 10, label: "10公里" },
];
const RECENT_CITIES_KEY = "mounting.recentExploreCities";
const RECENT_CITIES_MAX = 2;
const LOCATION_CONSENT_KEY = "mounting.locationConsent";

type RecentCity = {
  code: string;
  name: string;
  provinceName: string;
};

function loadRecentCities(): RecentCity[] {
  try {
    const raw = localStorage.getItem(RECENT_CITIES_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw) as unknown;
    if (!Array.isArray(parsed)) return [];
    return parsed
      .filter(
        (item): item is RecentCity =>
          !!item &&
          typeof item === "object" &&
          typeof (item as RecentCity).code === "string" &&
          typeof (item as RecentCity).name === "string" &&
          typeof (item as RecentCity).provinceName === "string",
      )
      .slice(-RECENT_CITIES_MAX);
  } catch {
    return [];
  }
}

function saveRecentCities(cities: RecentCity[]) {
  localStorage.setItem(RECENT_CITIES_KEY, JSON.stringify(cities));
}

function pushRecentCity(list: RecentCity[], city: RecentCity): RecentCity[] {
  return [...list.filter((item) => item.code !== city.code), city].slice(-RECENT_CITIES_MAX);
}

function isLocationConsentGranted(): boolean {
  try {
    return localStorage.getItem(LOCATION_CONSENT_KEY) === "granted";
  } catch {
    return false;
  }
}

function saveLocationConsentGranted() {
  localStorage.setItem(LOCATION_CONSENT_KEY, "granted");
}

function matchDistrictCode(list: DistrictRef[], preferred?: string | null) {
  if (preferred && list.some((item) => item.code === preferred)) return preferred;
  if (preferred === "") return "";
  return list[0]?.code ?? "";
}

function matchStreetName(list: DistrictRef[], preferred?: string | null) {
  if (preferred && list.some((item) => item.name === preferred)) return preferred;
  if (preferred === "") return "";
  return list[0]?.name ?? "";
}

function fallbackCity(provinces: ProvinceRef[]): RecentCity | null {
  const recents = loadRecentCities();
  const last = recents[recents.length - 1];
  const lastProvince = last
    ? provinces.find((province) => province.name === last.provinceName)
    : undefined;
  const lastCity = lastProvince?.cities.find((city) => city.code === last?.code);
  if (lastProvince && lastCity) {
    return {
      code: lastCity.code,
      name: lastCity.name,
      provinceName: lastProvince.name,
    };
  }
  const first = provinces[0];
  const city = first?.cities[0];
  if (!first || !city) return null;
  return {
    code: city.code,
    name: city.name,
    provinceName: first.name,
  };
}

function locationErrorMessage(err: unknown): string {
  const geo = geolocationErrorMessage(err);
  if (geo && geo !== "浏览器定位失败") return friendlyLocateError(geo);
  return friendlyLocateError(err);
}

function poiDistrictCode(
  poi: PoiRecord,
  districts: DistrictRef[],
  byName: DistrictRef[] = districts,
): string | null {
  if (!districts.length) return null;
  if (poi.district_code && districts.some((district) => district.code === poi.district_code)) {
    return poi.district_code;
  }
  const named = byName.find(
    (d) => poi.address.includes(d.name) || poi.name.includes(d.name),
  );
  if (named) return named.code;

  let best: DistrictRef | null = null;
  let bestKm = Infinity;
  for (const district of districts) {
    const km = distanceKm(
      district.center[0],
      district.center[1],
      poi.longitude,
      poi.latitude,
    );
    if (km < bestKm) {
      bestKm = km;
      best = district;
    }
  }
  return best?.code ?? null;
}

function buildDistrictLookup(pois: PoiRecord[], districts: DistrictRef[]) {
  const lookup = new Map<string, string>();
  if (!districts.length) return lookup;
  const codes = new Set(districts.map((district) => district.code));
  const byName = [...districts].sort((a, b) => b.name.length - a.name.length);
  for (const poi of pois) {
    if (poi.district_code && codes.has(poi.district_code)) {
      lookup.set(poi.poi_id, poi.district_code);
      continue;
    }
    const code = poiDistrictCode(poi, districts, byName);
    if (code) lookup.set(poi.poi_id, code);
  }
  return lookup;
}

function buildStreetLookup(pois: PoiRecord[], streets: DistrictRef[]) {
  const lookup = new Map<string, string>();
  if (!streets.length) return lookup;
  const byName = [...streets].sort((a, b) => b.name.length - a.name.length);
  for (const poi of pois) {
    const name = poiStreetName(poi, byName);
    if (name) lookup.set(poi.poi_id, name);
  }
  return lookup;
}

function streetNameHitsPoi(poi: PoiRecord, street: DistrictRef): boolean {
  if (poi.address.includes(street.name) || poi.name.includes(street.name)) return true;
  const short = street.name.replace(/[市区县旗镇]$/u, "").trim();
  if (short.length < 2 || short === street.name) return false;
  return poi.address.includes(short) || poi.name.includes(short);
}

function poiStreetName(poi: PoiRecord, streets: DistrictRef[]): string | null {
  if (!streets.length) return null;
  const byName = [...streets].sort((a, b) => b.name.length - a.name.length);
  const named = byName.find((street) => streetNameHitsPoi(poi, street));
  if (named) return named.name;

  let best: DistrictRef | null = null;
  let bestKm = Infinity;
  for (const street of streets) {
    const km = distanceKm(street.center[0], street.center[1], poi.longitude, poi.latitude);
    if (km < bestKm) {
      bestKm = km;
      best = street;
    }
  }
  return best?.name ?? null;
}

function poisCentroid(pois: PoiRecord[]): [number, number] | null {
  const points = pois.filter((poi) => poi.latitude !== 0 || poi.longitude !== 0);
  if (!points.length) return null;
  const lngs = points.map((poi) => poi.longitude).sort((a, b) => a - b);
  const lats = points.map((poi) => poi.latitude).sort((a, b) => a - b);
  const mid = Math.floor(points.length / 2);
  return [lngs[mid], lats[mid]];
}

export function ExplorePage({
  config,
  amapStatus,
  llmStatus,
  active = true,
  focusPoi = null,
}: Props) {
  const cacheOnly = !amapStatus.reachable;
  const amapKey = config.amap_key.trim();
  const mapEnabled = hasAmapKey(amapKey);
  const [regions, setRegions] = useState<ProvinceRef[]>([]);
  const [provinceName, setProvinceName] = useState("");
  const [cityCode, setCityCode] = useState("");
  const [districtCode, setDistrictCode] = useState("");
  const [streetName, setStreetName] = useState("");
  const [poiKind, setPoiKind] = useState<SpotKind | "all">("all");
  const [districts, setDistricts] = useState<DistrictRef[]>([]);
  const [streets, setStreets] = useState<DistrictRef[]>([]);
  const [cityCenter, setCityCenter] = useState<[number, number]>([116.397428, 39.90923]);
  const [cityCenterCode, setCityCenterCode] = useState("");
  const [gpsCenter, setGpsCenter] = useState<[number, number] | null>(null);
  const [gpsSelected, setGpsSelected] = useState(false);
  const [recenterToken, setRecenterToken] = useState(0);
  const [toast, setToast] = useState<{ id: number; text: string } | null>(null);
  const [pois, setPois] = useState<PoiRecord[]>([]);
  const [selectedPoi, setSelectedPoi] = useState<PoiRecord | null>(null);
  const [routes, setRoutes] = useState<NormalizedRoute[]>([]);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [loadingPois, setLoadingPois] = useState(false);
  const [poiError, setPoiError] = useState<string | null>(null);
  const [loadingRoutes, setLoadingRoutes] = useState(false);
  const [activeRouteKeyword, setActiveRouteKeyword] = useState<string | null>(null);
  const [routeSort, setRouteSort] = useState<RouteSortType>("0");
  const [recentCities, setRecentCities] = useState<RecentCity[]>(loadRecentCities);
  const [showConsentDialog, setShowConsentDialog] = useState(false);
  const [sessionDenied, setSessionDenied] = useState(false);
  const [locating, setLocating] = useState(false);
  const [regionSwitching, setRegionSwitching] = useState(false);
  const [awaitingLocatedRegion, setAwaitingLocatedRegion] = useState(false);
  const [locationError, setLocationError] = useState<string | null>(null);
  const [panelTab, setPanelTab] = useState<"list" | "qa">("list");
  const [distanceKmLimit, setDistanceKmLimit] = useState(0);
  const [, setMapBounds] = useState<MapViewBounds | null>(null);
  const [, setMapPois] = useState<PoiRecord[]>([]);
  const refreshTimerRef = useRef<number | null>(null);
  const mapViewTimerRef = useRef<number | null>(null);
  const mapRefreshTimerRef = useRef<number | null>(null);
  const mapBoundsRef = useRef<MapViewBounds | null>(null);
  const lastMapCityRef = useRef("");
  const boundsQueryRef = useRef(0);
  const mapFetchGenRef = useRef(0);
  const locatingRef = useRef(false);
  const awaitingLocatedRegionRef = useRef(false);
  const cityCodeRef = useRef(cityCode);
  const cityCenterCodeRef = useRef(cityCenterCode);
  const districtsRef = useRef(districts);
  const streetsRef = useRef(streets);
  const districtCodeRef = useRef(districtCode);
  const streetNameRef = useRef(streetName);
  const gpsCenterRef = useRef(gpsCenter);
  const regionsRef = useRef(regions);
  const pendingDistrictRef = useRef<string | null>(null);
  const pendingStreetRef = useRef<string | null>(null);
  const pendingFocusPoiRef = useRef<PoiRecord | null>(null);
  const selectedFocusIdRef = useRef<string | null>(null);
  const handledFocusTokenRef = useRef<number | null>(null);
  const locateRequestRef = useRef(0);
  const districtLoadGenRef = useRef(0);
  const poiCacheRef = useRef(new Map<string, PoiRecord[]>());
  const districtCacheRef = useRef(new Map<string, DistrictRef[]>());
  const streetCacheRef = useRef(new Map<string, DistrictRef[]>());
  const regionSwitchingRef = useRef(false);
  const routesRequestRef = useRef(0);
  const dismissToast = useCallback(() => setToast(null), []);
  const showToast = useCallback((text: string) => setToast({ id: Date.now(), text }), []);
  const setAwaitingRegion = useCallback((value: boolean) => {
    awaitingLocatedRegionRef.current = value;
    setAwaitingLocatedRegion(value);
  }, []);
  const poiListHidden = awaitingLocatedRegion || regionSwitching;

  useEffect(() => {
    cityCodeRef.current = cityCode;
    mapFetchGenRef.current += 1;
    lastMapCityRef.current = "";
  }, [cityCode]);

  useEffect(() => {
    cityCenterCodeRef.current = cityCenterCode;
  }, [cityCenterCode]);

  useEffect(() => {
    districtsRef.current = districts;
  }, [districts]);

  useEffect(() => {
    streetsRef.current = streets;
  }, [streets]);

  useEffect(() => {
    districtCodeRef.current = districtCode;
  }, [districtCode]);

  useEffect(() => {
    streetNameRef.current = streetName;
  }, [streetName]);

  useEffect(() => {
    gpsCenterRef.current = gpsCenter;
    if (!gpsCenter) setGpsSelected(false);
  }, [gpsCenter]);

  useEffect(() => {
    regionsRef.current = regions;
  }, [regions]);

  const refreshPoisFromDb = useCallback(async () => {
    const code = cityCodeRef.current;
    if (!code) return;
    const list = validPois(await api.getPoisByCity(code));
    if (cityCodeRef.current !== code) return;
    poiCacheRef.current.set(code, list);
    setPois(list);
    if (list.length) {
      setPoiError(null);
      if (cityCenterCodeRef.current !== code) {
        const derived = poisCentroid(list);
        if (derived) {
          setCityCenter(derived);
          setCityCenterCode(code);
        }
      }
    }
  }, []);

  const releaseLocatedRegion = useCallback(() => {
    setAwaitingRegion(false);
    void refreshPoisFromDb();
  }, [refreshPoisFromDb, setAwaitingRegion]);

  const schedulePoiRefresh = useCallback(() => {
    if (refreshTimerRef.current !== null) {
      window.clearTimeout(refreshTimerRef.current);
    }
    refreshTimerRef.current = window.setTimeout(() => {
      refreshTimerRef.current = null;
      refreshPoisFromDb().catch(console.error);
    }, 3000);
  }, [refreshPoisFromDb]);

  const queryMapPois = useCallback(async (bounds: MapViewBounds) => {
    if (locatingRef.current || awaitingLocatedRegionRef.current || !cityCodeRef.current) return;
    const requestId = ++boundsQueryRef.current;
    try {
      const list = validPois(
        await api.getPoisInBounds(bounds.minLng, bounds.minLat, bounds.maxLng, bounds.maxLat),
      );
      if (requestId !== boundsQueryRef.current) return;
      const current = mapBoundsRef.current;
      if (!current || current !== bounds) return;
      setMapPois(list);
    } catch (err) {
      console.error(err);
    }
  }, []);

  const scheduleMapPoiRefresh = useCallback(() => {
    if (mapRefreshTimerRef.current !== null) {
      window.clearTimeout(mapRefreshTimerRef.current);
    }
    mapRefreshTimerRef.current = window.setTimeout(() => {
      mapRefreshTimerRef.current = null;
      const bounds = mapBoundsRef.current;
      if (bounds) queryMapPois(bounds).catch(console.error);
    }, 1500);
  }, [queryMapPois]);

  const handleMapViewChange = useCallback(
    (bounds: MapViewBounds, _viewCenter: [number, number]) => {
      mapBoundsRef.current = bounds;
      setMapBounds(bounds);
      const gen = ++mapFetchGenRef.current;
      if (mapViewTimerRef.current !== null) {
        window.clearTimeout(mapViewTimerRef.current);
      }
      mapViewTimerRef.current = window.setTimeout(() => {
        mapViewTimerRef.current = null;
        if (gen !== mapFetchGenRef.current) return;
        if (locatingRef.current || awaitingLocatedRegionRef.current || !cityCodeRef.current) return;
        const latest = mapBoundsRef.current;
        if (!latest) return;
        queryMapPois(latest).catch(console.error);
        const lng = (latest.minLng + latest.maxLng) / 2;
        const lat = (latest.minLat + latest.maxLat) / 2;
        if (cacheOnly) return;
        api
          .resolveLocation(lng, lat)
          .then(async (resolved) => {
            if (gen !== mapFetchGenRef.current) return;
            if (locatingRef.current || awaitingLocatedRegionRef.current || !cityCodeRef.current) return;
            if (mapBoundsRef.current !== latest) return;
            const sameCity = resolved.city_code === cityCodeRef.current;
            const sameDistrict =
              !resolved.district_code || resolved.district_code === districtCodeRef.current;
            if (!resolved.city_code || (sameCity && sameDistrict)) return;
            const scopeKey = `${resolved.city_code}:${resolved.district_code || ""}`;
            if (lastMapCityRef.current === scopeKey) return;
            lastMapCityRef.current = scopeKey;
            await api.ensureCityPoi(
              resolved.city_code,
              false,
              true,
              resolved.district_code || undefined,
            );
          })
          .catch(console.error);
      }, 400);
    },
    [cacheOnly, queryMapPois],
  );

  useEffect(() => {
    return () => {
      if (refreshTimerRef.current !== null) {
        window.clearTimeout(refreshTimerRef.current);
      }
      if (mapViewTimerRef.current !== null) {
        window.clearTimeout(mapViewTimerRef.current);
      }
      if (mapRefreshTimerRef.current !== null) {
        window.clearTimeout(mapRefreshTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    if (!cityCode) return;

    let disposed = false;
    const unsubs: Array<() => void> = [];
    const track = (promise: Promise<() => void>) => {
      promise
        .then((unsub) => {
          if (disposed) unsub();
          else unsubs.push(unsub);
        })
        .catch(console.error);
    };

    track(
      listen<{ cityCode?: string }>("poi-city-progress", (event) => {
        if (event.payload.cityCode === cityCode) {
          schedulePoiRefresh();
        }
        scheduleMapPoiRefresh();
      }),
    );
    track(
      listen<{ cityCode?: string }>("poi-city-done", (event) => {
        const bounds = mapBoundsRef.current;
        if (bounds) queryMapPois(bounds).catch(console.error);
        if (event.payload.cityCode !== cityCode) return;
        if (refreshTimerRef.current !== null) {
          window.clearTimeout(refreshTimerRef.current);
          refreshTimerRef.current = null;
        }
        refreshPoisFromDb()
          .then(async () => {
            const list = validPois(await api.getPoisByCity(cityCode));
            if (!list.length) {
              setPoiError("未找到该城市的自然景点，请检查高德 Key 是否开通了「Web 服务」权限");
            }
          })
          .catch(console.error);
      }),
    );
    track(
      listen<{ cityCode?: string; error?: string }>("poi-city-error", (event) => {
        if (event.payload.cityCode && event.payload.cityCode === lastMapCityRef.current) {
          lastMapCityRef.current = "";
        }
        scheduleMapPoiRefresh();
        if (event.payload.cityCode !== cityCode) return;
        setPoiError(event.payload.error || "拉取景点失败");
        refreshPoisFromDb().catch(console.error);
      }),
    );

    return () => {
      disposed = true;
      unsubs.forEach((u) => u());
    };
  }, [cityCode, queryMapPois, refreshPoisFromDb, scheduleMapPoiRefresh, schedulePoiRefresh]);

  useEffect(() => {
    const load = cacheOnly ? api.getCachedRegions() : api.getRegions();
    load.then((data) => setRegions(data.provinces)).catch(console.error);
  }, [cacheOnly]);

  const cities = useMemo(
    () => regions.find((p) => p.name === provinceName)?.cities || [],
    [regions, provinceName],
  );

  const selectedDistrict = useMemo(
    () => districts.find((d) => d.code === districtCode) || null,
    [districts, districtCode],
  );

  const selectedStreet = useMemo(
    () => streets.find((street) => street.name === streetName) || null,
    [streets, streetName],
  );

  const selectedCity = useMemo(
    () => cities.find((c) => c.code === cityCode) || null,
    [cities, cityCode],
  );

  const poiListTitle =
    selectedStreet?.name || selectedDistrict?.name || selectedCity?.name || "当前区域";

  const cityPois = useMemo(() => {
    if (poiListHidden) return [];
    if (cityCenterCode !== cityCode) return pois;
    const nearby = pois.filter(
      (poi) =>
        distanceKm(cityCenter[0], cityCenter[1], poi.longitude, poi.latitude) <= CITY_POI_MAX_KM,
    );
    return nearby.length ? nearby : pois;
  }, [cityCenter, cityCenterCode, cityCode, poiListHidden, pois]);

  const districtLookup = useMemo(
    () => (poiListHidden ? new Map<string, string>() : buildDistrictLookup(cityPois, districts)),
    [cityPois, districts, poiListHidden],
  );
  const districtPois = useMemo(() => {
    if (poiListHidden) return [];
    if (!districtCode) return cityPois;
    return cityPois.filter((poi) => districtLookup.get(poi.poi_id) === districtCode);
  }, [cityPois, districtCode, districtLookup, poiListHidden]);
  const streetLookup = useMemo(
    () => (poiListHidden ? new Map<string, string>() : buildStreetLookup(districtPois, streets)),
    [districtPois, poiListHidden, streets],
  );

  const regionPois = useMemo(() => {
    if (!streetName) return districtPois;
    const selected = streets.find((street) => street.name === streetName) ?? null;
    return districtPois.filter((poi) => {
      if (streetLookup.get(poi.poi_id) === streetName) return true;
      if (!selected) return false;
      return (
        distanceKm(selected.center[0], selected.center[1], poi.longitude, poi.latitude) <=
        STREET_NEAR_KM
      );
    });
  }, [districtPois, streetLookup, streetName, streets]);

  const kindCounts = useMemo(() => {
    const counts = new Map<SpotKind, number>();
    for (const poi of regionPois) {
      const kind = classifyPoi(poi);
      counts.set(kind, (counts.get(kind) ?? 0) + 1);
    }
    return counts;
  }, [regionPois]);

  const availableKinds = useMemo(
    () => SPOT_KIND_OPTIONS.filter((kind) => (kindCounts.get(kind.id) ?? 0) > 0),
    [kindCounts],
  );

  const distanceOrigin = selectedPoi
    ? ([selectedPoi.longitude, selectedPoi.latitude] as [number, number])
    : gpsSelected
      ? gpsCenter
      : null;

  const filterByDistance = useCallback(
    (list: PoiRecord[]) => {
      if (!distanceOrigin) return list;
      const origin = distanceOrigin;
      const next = distanceKmLimit
        ? list.filter(
            (poi) =>
              distanceKm(origin[0], origin[1], poi.longitude, poi.latitude) <= distanceKmLimit,
          )
        : list;
      return [...next].sort(
        (a, b) =>
          distanceKm(origin[0], origin[1], a.longitude, a.latitude) -
          distanceKm(origin[0], origin[1], b.longitude, b.latitude),
      );
    },
    [distanceKmLimit, distanceOrigin],
  );

  const visiblePois = useMemo(() => {
    if (poiListHidden) return [];
    const list = poiKind === "all" ? regionPois : regionPois.filter((poi) => classifyPoi(poi) === poiKind);
    let next = list;
    if (
      selectedPoi &&
      pendingFocusPoiRef.current?.poi_id === selectedPoi.poi_id &&
      !list.some((poi) => poi.poi_id === selectedPoi.poi_id)
    ) {
      next = [selectedPoi, ...list];
    }
    const filtered = filterByDistance(next);
    if (distanceOrigin) return filtered;
    return [...filtered].sort(comparePoiPopularity);
  }, [distanceOrigin, filterByDistance, poiKind, poiListHidden, regionPois, selectedPoi]);

  const mapDisplayPois = useMemo(() => {
    if (poiListHidden) return [];
    const cameraReady =
      Boolean(gpsCenter) ||
      Boolean(selectedStreet) ||
      Boolean(selectedDistrict) ||
      cityCenterCode === cityCode;
    if (!cameraReady) return [];
    if (selectedPoi && !visiblePois.some((poi) => poi.poi_id === selectedPoi.poi_id)) {
      return [selectedPoi, ...visiblePois];
    }
    return visiblePois;
  }, [
    cityCenterCode,
    cityCode,
    gpsCenter,
    poiListHidden,
    selectedDistrict,
    selectedPoi,
    selectedStreet,
    visiblePois,
  ]);

  const center = useMemo<[number, number]>(() => {
    if (selectedPoi) return [selectedPoi.longitude, selectedPoi.latitude];
    if (gpsCenter) return gpsCenter;
    if (selectedStreet) return selectedStreet.center;
    if (selectedDistrict) return selectedDistrict.center;
    return cityCenter;
  }, [selectedPoi, gpsCenter, selectedStreet, selectedDistrict, cityCenter]);

  useEffect(() => {
    if (poiKind !== "all" && !(kindCounts.get(poiKind) ?? 0)) {
      setPoiKind("all");
    }
  }, [kindCounts, poiKind]);

  const finishRegionSwitch = useCallback(() => {
    if (!regionSwitchingRef.current) return;
    regionSwitchingRef.current = false;
    setRegionSwitching(false);
  }, []);

  const beginManualRegionSwitch = useCallback(
    (nextCityCode: string) => {
      pendingFocusPoiRef.current = null;
      selectedFocusIdRef.current = null;
      pendingDistrictRef.current = null;
      pendingStreetRef.current = null;
      setAwaitingRegion(false);
      setGpsCenter(null);
      if (nextCityCode !== cityCodeRef.current) {
        regionSwitchingRef.current = true;
        setRegionSwitching(true);
        setPois([]);
        setMapPois([]);
        setLoadingPois(true);
        setPoiKind("all");
      }
    },
    [setAwaitingRegion],
  );

  const applyCachedCityFilters = useCallback((nextCity: string) => {
    const cachedDistricts = districtCacheRef.current.get(nextCity);
    if (!cachedDistricts?.length) {
      setDistricts([]);
      setStreets([]);
      setDistrictCode("");
      setStreetName("");
      return;
    }
    setDistricts(cachedDistricts);
    const nextDistrict = matchDistrictCode(cachedDistricts);
    setDistrictCode(nextDistrict);
    if (!nextDistrict) {
      setStreets([]);
      setStreetName("");
      return;
    }
    const cachedStreets = streetCacheRef.current.get(nextDistrict);
    if (!cachedStreets) {
      setStreets([]);
      setStreetName("");
      return;
    }
    setStreets(cachedStreets);
    setStreetName(matchStreetName(cachedStreets));
  }, []);

  useEffect(() => {
    const gen = ++districtLoadGenRef.current;
    setPoiKind("all");
    if (pendingDistrictRef.current == null) {
      pendingStreetRef.current = null;
    }
    if (!cityCode) {
      setDistricts([]);
      setStreets([]);
      setDistrictCode("");
      finishRegionSwitch();
      return;
    }

    const applyDistricts = (list: DistrictRef[]) => {
      if (gen !== districtLoadGenRef.current) return;
      setDistricts(list);
      const pending = pendingDistrictRef.current;
      pendingDistrictRef.current = null;
      const nextDistrict = matchDistrictCode(list, pending);
      setDistrictCode(nextDistrict);
      if (pending === "") pendingStreetRef.current = "";
      if (!nextDistrict) {
        setStreets([]);
        setStreetName("");
        finishRegionSwitch();
        releaseLocatedRegion();
      }
    };

    const cached = districtCacheRef.current.get(cityCode);
    if (cached) {
      applyDistricts(cached);
      return;
    }

    setDistricts([]);
    setStreets([]);
    let cancelled = false;
    api
      .getCityDistricts(cityCode)
      .then((list) => {
        if (cancelled) return;
        districtCacheRef.current.set(cityCode, list);
        applyDistricts(list);
      })
      .catch((err) => {
        console.error(err);
        finishRegionSwitch();
        releaseLocatedRegion();
      });

    return () => {
      cancelled = true;
    };
  }, [cityCode, finishRegionSwitch, releaseLocatedRegion]);

  useEffect(() => {
    if (!districtCode) {
      pendingStreetRef.current = null;
      setStreets([]);
      setStreetName("");
      if (!regionSwitchingRef.current) releaseLocatedRegion();
      return;
    }

    const applyStreets = (list: DistrictRef[]) => {
      setStreets(list);
      const pending = pendingStreetRef.current;
      pendingStreetRef.current = null;
      setStreetName(matchStreetName(list, pending));
      finishRegionSwitch();
      releaseLocatedRegion();
    };

    const cached = streetCacheRef.current.get(districtCode);
    if (cached) {
      applyStreets(cached);
      return;
    }

    setStreets([]);
    if (pendingStreetRef.current == null) setStreetName("");

    let cancelled = false;
    api
      .getDistrictStreets(districtCode)
      .then((list) => {
        if (cancelled) return;
        streetCacheRef.current.set(districtCode, list);
        applyStreets(list);
      })
      .catch((err) => {
        console.error(err);
        finishRegionSwitch();
        releaseLocatedRegion();
      });

    return () => {
      cancelled = true;
    };
  }, [districtCode, finishRegionSwitch, releaseLocatedRegion]);

  useEffect(() => {
    if (!selectedPoi) return;
    if (pendingFocusPoiRef.current?.poi_id === selectedPoi.poi_id) return;
    if (!visiblePois.some((poi) => poi.poi_id === selectedPoi.poi_id)) {
      routesRequestRef.current += 1;
      setSelectedPoi(null);
      setRoutes([]);
      setErrors({});
      setActiveRouteKeyword(null);
      setLoadingRoutes(false);
    }
  }, [districtCode, streetName, cityCode]);

  useEffect(() => {
    if (!cityCode) return;

    let cancelled = false;
    const code = cityCode;
    (async () => {
      const keepFocus =
        pendingFocusPoiRef.current != null &&
        selectedFocusIdRef.current === pendingFocusPoiRef.current.poi_id;
      setPoiError(null);
      if (!keepFocus && !locatingRef.current && !awaitingLocatedRegionRef.current) {
        routesRequestRef.current += 1;
        setSelectedPoi(null);
        setRoutes([]);
        setErrors({});
        setActiveRouteKeyword(null);
        setLoadingRoutes(false);
      }

      const cached = poiCacheRef.current.get(code);
      if (cached?.length) {
        setPois(cached);
        setLoadingPois(false);
        if (!keepFocus) {
          const derived = poisCentroid(cached);
          if (derived) {
            setCityCenter(derived);
            setCityCenterCode(code);
          }
        }
      } else {
        setPois([]);
        setLoadingPois(true);
      }

      try {
        const listPromise = api.getPoisByCity(code);
        const centerPromise = api.getCityCenter(code).catch(() => null);
        const district = pendingDistrictRef.current || districtCodeRef.current || undefined;
        const ensurePromise = cacheOnly
          ? Promise.resolve(0)
          : api.ensureCityPoi(code, false, false, district);

        const list = validPois(await listPromise);
        if (cancelled) return;
        poiCacheRef.current.set(code, list);
        setPois(list);
        if (list.length) {
          setPoiError(null);
          if (!keepFocus) {
            const derived = poisCentroid(list);
            if (derived) {
              setCityCenter(derived);
              setCityCenterCode(code);
            }
          }
        }
        setLoadingPois(false);

        const networkCenter = await centerPromise;
        if (cancelled) return;
        if (!keepFocus && networkCenter && cityCenterCodeRef.current !== code) {
          const nearby = list.filter(
            (poi) =>
              distanceKm(networkCenter[0], networkCenter[1], poi.longitude, poi.latitude) <=
              CITY_POI_MAX_KM,
          );
          if (nearby.length || !list.length) {
            setCityCenter(networkCenter);
            setCityCenterCode(code);
          }
        }

        await ensurePromise;
      } catch (err) {
        if (!cancelled) {
          setPoiError(String(err));
          if (!poiCacheRef.current.get(code)?.length) {
            setPois([]);
          }
        }
      } finally {
        if (!cancelled) setLoadingPois(false);
      }
    })().catch(console.error);

    return () => {
      cancelled = true;
    };
  }, [cacheOnly, cityCode]);

  useEffect(() => {
    if (cacheOnly || !cityCode || !districtCode) return;
    api.ensureCityPoi(cityCode, false, false, districtCode).catch(console.error);
  }, [cacheOnly, cityCode, districtCode]);

  const loadRoutes = async (
    poi: PoiRecord,
    forceRefresh = false,
    keywordOverride?: string,
    sortType: RouteSortType = routeSort,
  ) => {
    const requestId = ++routesRequestRef.current;
    setLoadingRoutes(true);
    try {
      const keywords = keywordOverride ? [keywordOverride] : buildRouteKeywords(poi);
      let lastResult: Awaited<ReturnType<typeof api.searchRoutes>> = {
        routes: [],
        provider_errors: {},
        pagination: {},
      };

      const place = {
        streetName,
        districtName: selectedDistrict?.name ?? "",
        cityName: selectedCity?.name ?? poi.city_name,
      };

      if (keywordOverride) {
        const result = await api.searchRoutes(keywordOverride, forceRefresh, undefined, sortType);
        if (requestId !== routesRequestRef.current) return;
        const routes = filterRoutesForPoi(result.routes, poi, place);
        setRoutes(routes);
        setErrors(result.provider_errors);
        setActiveRouteKeyword(keywordOverride);
        return;
      }

      for (const keyword of keywords) {
        const result = await api.searchRoutes(keyword, forceRefresh, undefined, sortType);
        if (requestId !== routesRequestRef.current) return;
        const routes = filterRoutesForPoi(result.routes, poi, place);
        lastResult = result;
        if (routes.length) {
          setRoutes(routes);
          setErrors(result.provider_errors);
          setActiveRouteKeyword(keyword);
          return;
        }
      }

      if (requestId !== routesRequestRef.current) return;
      setRoutes([]);
      setErrors(lastResult.provider_errors);
      setActiveRouteKeyword(null);
    } catch (err) {
      if (requestId !== routesRequestRef.current) return;
      console.error(err);
      setRoutes([]);
      setErrors({ "2bulu": String(err) });
    } finally {
      if (requestId === routesRequestRef.current) {
        setLoadingRoutes(false);
      }
    }
  };
  const loadRoutesRef = useRef(loadRoutes);
  loadRoutesRef.current = loadRoutes;

  const selectPoi = async (poi: PoiRecord) => {
    if (locatingRef.current) return;
    const latest = pois.find((p) => p.poi_id === poi.poi_id) ?? poi;
    setGpsSelected(false);
    setSelectedPoi(latest);
    await loadRoutes(latest);
  };

  const selectUserLocation = () => {
    if (locatingRef.current || !gpsCenterRef.current) return;
    pendingFocusPoiRef.current = null;
    selectedFocusIdRef.current = null;
    setPanelTab("list");
    setGpsSelected(true);
    if (!selectedPoi) return;
    routesRequestRef.current += 1;
    setSelectedPoi(null);
    setRoutes([]);
    setErrors({});
    setActiveRouteKeyword(null);
    setLoadingRoutes(false);
  };

  const clearPoi = () => {
    pendingFocusPoiRef.current = null;
    selectedFocusIdRef.current = null;
    routesRequestRef.current += 1;
    setGpsSelected(false);
    setSelectedPoi(null);
    setRoutes([]);
    setErrors({});
    setActiveRouteKeyword(null);
    setLoadingRoutes(false);
  };

  const refreshPoiFlags = async () => {
    if (!cityCode) return;
    const list = validPois(await api.getPoisByCity(cityCode));
    setPois(list);
    if (selectedPoi) {
      const updated = list.find((p) => p.poi_id === selectedPoi.poi_id);
      if (updated) setSelectedPoi(updated);
    }
  };

  const retryPoiLoad = async () => {
    if (!cityCode || cacheOnly) return;
    setPoiError(null);
    try {
      await api.ensureCityPoi(cityCode, true, false, districtCode || undefined);
    } catch (err) {
      setPoiError(String(err));
    }
  };

  const rememberCity = useCallback((city: { code: string; name: string }, province: string) => {
    if (!city.code) return;
    setRecentCities((prev) => {
      const last = prev[prev.length - 1];
      if (last?.code === city.code && last.provinceName === province) return prev;
      const next = pushRecentCity(prev, {
        code: city.code,
        name: city.name,
        provinceName: province,
      });
      saveRecentCities(next);
      return next;
    });
  }, []);

  const applyFallbackCity = useCallback(
    (provinces: ProvinceRef[]) => {
      if (pendingFocusPoiRef.current) return;
      const picked = fallbackCity(provinces);
      if (!picked) return;
      beginManualRegionSwitch(picked.code);
      setProvinceName(picked.provinceName);
      applyCachedCityFilters(picked.code);
      setCityCode(picked.code);
    },
    [applyCachedCityFilters, beginManualRegionSwitch],
  );

  const applyResolvedLocation = useCallback(
    (resolved: ResolvedLocation) => {
      rememberCity(
        { code: resolved.city_code, name: resolved.city_name },
        resolved.province_name,
      );
      setProvinceName(resolved.province_name);
      const districtPreferred = resolved.district_code || "";
      const street = (resolved.street_name || "").trim();
      const streetPreferred = street || (resolved.district_code ? null : "");
      pendingDistrictRef.current = districtPreferred;
      pendingStreetRef.current = streetPreferred;
      if (cityCodeRef.current === resolved.city_code) {
        if (districtsRef.current.length) {
          pendingDistrictRef.current = null;
          districtLoadGenRef.current += 1;
          setDistrictCode(matchDistrictCode(districtsRef.current, districtPreferred));
        }
        const sameDistrict =
          !resolved.district_code || districtCodeRef.current === resolved.district_code;
        if (sameDistrict) {
          if (street && streetsRef.current.some((item) => item.name === street)) {
            pendingStreetRef.current = null;
            setStreetName(street);
            releaseLocatedRegion();
            return;
          }
          if (!street) {
            pendingStreetRef.current = null;
            setStreetName(matchStreetName(streetsRef.current, streetPreferred));
            releaseLocatedRegion();
            return;
          }
        }
        setAwaitingRegion(true);
        return;
      }
      setAwaitingRegion(true);
      setCityCode(resolved.city_code);
    },
    [releaseLocatedRegion, rememberCity, setAwaitingRegion],
  );

  const alreadyAtLocation = useCallback((resolved: ResolvedLocation, coords: [number, number]) => {
    const bounds = mapBoundsRef.current;
    const mapCenter: [number, number] | null = bounds
      ? [(bounds.minLng + bounds.maxLng) / 2, (bounds.minLat + bounds.maxLat) / 2]
      : gpsCenterRef.current;
    if (!mapCenter || !coordsClose(mapCenter, coords)) return false;
    if (cityCodeRef.current !== resolved.city_code) return false;
    if (resolved.district_code && districtCodeRef.current !== resolved.district_code) {
      return false;
    }
    const wantStreet = (resolved.street_name || "").trim();
    const haveStreet = (streetNameRef.current || "").trim();
    if (wantStreet && haveStreet !== wantStreet) return false;
    return true;
  }, []);

  const beginLocateMove = useCallback(() => {
    mapFetchGenRef.current += 1;
    lastMapCityRef.current = "";
    if (mapViewTimerRef.current !== null) {
      window.clearTimeout(mapViewTimerRef.current);
      mapViewTimerRef.current = null;
    }
    routesRequestRef.current += 1;
    setAwaitingRegion(true);
    setLoadingPois(true);
    setMapPois([]);
    setSelectedPoi(null);
    setRoutes([]);
    setErrors({});
    setActiveRouteKeyword(null);
    setLoadingRoutes(false);
  }, [setAwaitingRegion]);

  const locateCurrentDistrict = useCallback(async () => {
    pendingFocusPoiRef.current = null;
    selectedFocusIdRef.current = null;
    const requestId = ++locateRequestRef.current;
    locatingRef.current = true;
    setLocating(true);
    setLocationError(null);
    try {
      const pos = await readExploreCoordinates({
        amapKey,
        getNativeLocation: () => api.getDeviceLocation(),
      });
      if (requestId !== locateRequestRef.current) return;
      const coarse = isCoarseExploreLocation(pos);
      const nextCenter: [number, number] = [pos.longitude, pos.latitude];
      if (!coarse) {
        setGpsCenter(nextCenter);
        setGpsSelected(true);
        setCityCenter(nextCenter);
        setRecenterToken(requestId);
      }

      const resolved = await api.resolveLocation(pos.longitude, pos.latitude);
      if (requestId !== locateRequestRef.current) return;
      const applied = coarse
        ? { ...resolved, district_code: "", district_name: "", street_name: "" }
        : resolved;
      if (!coarse && alreadyAtLocation(applied, nextCenter)) {
        releaseLocatedRegion();
        setGpsSelected(true);
        return;
      }
      beginLocateMove();
      setSelectedPoi(null);
      if (coarse) {
        setGpsCenter(null);
        setGpsSelected(false);
      } else {
        setGpsCenter(nextCenter);
        setGpsSelected(true);
      }
      setCityCenter(nextCenter);
      setCityCenterCode(applied.city_code);
      setRecenterToken(requestId);
      applyResolvedLocation(applied);
      if (coarse) {
        showToast("只定位到城市，未能获取精确位置。可再试一次，或手动选择区县。");
      }
    } catch (err) {
      if (requestId !== locateRequestRef.current) return;
      const message = locationErrorMessage(err);
      setLocationError(message);
      showToast(message);
      releaseLocatedRegion();
      if (!cityCodeRef.current) applyFallbackCity(regionsRef.current);
    } finally {
      if (requestId === locateRequestRef.current) {
        locatingRef.current = false;
        setLocating(false);
      }
    }
  }, [
    alreadyAtLocation,
    applyFallbackCity,
    applyResolvedLocation,
    beginLocateMove,
    amapKey,
    releaseLocatedRegion,
    showToast,
  ]);

  const locateCurrentDistrictRef = useRef(locateCurrentDistrict);
  useEffect(() => {
    locateCurrentDistrictRef.current = locateCurrentDistrict;
  }, [locateCurrentDistrict]);

  const applyFocusPoi = useCallback(
    async (poi: PoiRecord, mode: "poi" | "place" = "poi") => {
      locateRequestRef.current += 1;
      locatingRef.current = false;
      pendingFocusPoiRef.current = poi;
      setAwaitingRegion(false);
      setGpsCenter(null);
      setLocating(false);
      setShowConsentDialog(false);
      setLocationError(null);
      setPoiKind("all");
      rememberCity({ code: poi.city_code, name: poi.city_name }, poi.province_name);
      setProvinceName(poi.province_name);

      if (mode === "place") {
        selectedFocusIdRef.current = null;
        pendingDistrictRef.current = poi.district_code || null;
        pendingStreetRef.current = null;
        setSelectedPoi(null);
        setRoutes([]);
        setErrors({});
        setActiveRouteKeyword(null);
        setLoadingRoutes(false);
        setStreetName("");
        if (cityCodeRef.current !== poi.city_code) {
          setCityCode(poi.city_code);
        } else if (districtsRef.current.length) {
          pendingDistrictRef.current = null;
          districtLoadGenRef.current += 1;
          setDistrictCode(matchDistrictCode(districtsRef.current, poi.district_code));
        }
        try {
          const resolved = await api.resolveLocation(poi.longitude, poi.latitude);
          if (pendingFocusPoiRef.current?.poi_id !== poi.poi_id) return;
          applyResolvedLocation(resolved);
        } catch (err) {
          console.error(err);
        }
        return;
      }

      selectedFocusIdRef.current = poi.poi_id;
      setCityCenter([poi.longitude, poi.latitude]);
      setCityCenterCode(poi.city_code);
      setSelectedPoi(poi);
      if (cityCodeRef.current !== poi.city_code) {
        pendingDistrictRef.current = null;
        pendingStreetRef.current = null;
        setCityCode(poi.city_code);
      }
      void loadRoutesRef.current(poi);
      try {
        const resolved = await api.resolveLocation(poi.longitude, poi.latitude);
        if (pendingFocusPoiRef.current?.poi_id !== poi.poi_id) return;
        applyResolvedLocation(resolved);
      } catch (err) {
        console.error(err);
        if (pendingFocusPoiRef.current?.poi_id !== poi.poi_id) return;
        pendingDistrictRef.current = null;
        pendingStreetRef.current = null;
        districtLoadGenRef.current += 1;
        setDistrictCode("");
        setStreetName("");
        if (cityCodeRef.current !== poi.city_code) {
          setCityCode(poi.city_code);
        }
      }
    },
    [applyResolvedLocation, rememberCity, setAwaitingRegion],
  );

  useEffect(() => {
    if (!focusPoi) return;
    if (handledFocusTokenRef.current === focusPoi.token) return;
    handledFocusTokenRef.current = focusPoi.token;
    void applyFocusPoi(focusPoi.poi, focusPoi.mode ?? "poi");
  }, [applyFocusPoi, focusPoi]);

  useEffect(() => {
    if (!cacheOnly || !regions.length) return;
    if (pendingFocusPoiRef.current) return;
    if (provinceName && !regions.some((p) => p.name === provinceName)) {
      applyFallbackCity(regions);
    }
  }, [applyFallbackCity, cacheOnly, provinceName, regions]);

  useEffect(() => {
    if (!active || !regions.length) return;
    if (pendingFocusPoiRef.current) return;
    if (!mapEnabled) {
      if (!cityCodeRef.current) applyFallbackCity(regions);
      return;
    }
    if (isLocationConsentGranted()) {
      if (locatingRef.current) return;
      if (gpsCenterRef.current) {
        void refreshPoisFromDb();
        return;
      }
      void locateCurrentDistrictRef.current();
      return;
    }
    if (sessionDenied) {
      if (!cityCodeRef.current) applyFallbackCity(regions);
      return;
    }
    if (!cityCodeRef.current) applyFallbackCity(regions);
    setShowConsentDialog(true);
  }, [active, applyFallbackCity, mapEnabled, refreshPoisFromDb, regions, sessionDenied]);

  useEffect(() => {
    if (active) return;
    pendingFocusPoiRef.current = null;
  }, [active]);

  useEffect(() => {
    if (!cityCode) return;
    const regionLocked =
      Boolean(gpsCenter) || Boolean(selectedStreet) || Boolean(selectedDistrict);
    if (!regionLocked && cityCenterCode !== cityCode) return;
    const timer = window.setTimeout(() => {
      setRecenterToken((token) => token + 1);
    }, 50);
    return () => window.clearTimeout(timer);
  }, [cityCenter, cityCenterCode, cityCode, gpsCenter, selectedDistrict, selectedStreet]);

  const selectRecentCity = (city: RecentCity) => {
    beginManualRegionSwitch(city.code);
    setProvinceName(city.provinceName);
    if (cityCodeRef.current === city.code && districtsRef.current.length) {
      districtLoadGenRef.current += 1;
      const nextDistrict = matchDistrictCode(districtsRef.current);
      setDistrictCode(nextDistrict);
      if (nextDistrict === districtCodeRef.current) {
        setStreetName(matchStreetName(streetsRef.current));
        finishRegionSwitch();
      } else {
        setStreetName("");
      }
    } else {
      applyCachedCityFilters(city.code);
      setCityCode(city.code);
    }
    rememberCity(city, city.provinceName);
  };

  const grantLocation = () => {
    saveLocationConsentGranted();
    setShowConsentDialog(false);
    void locateCurrentDistrict();
  };

  const denyLocation = () => {
    setShowConsentDialog(false);
    setSessionDenied(true);
    applyFallbackCity(regions);
  };

  const locateFromToolbar = () => {
    saveLocationConsentGranted();
    setShowConsentDialog(false);
    void locateCurrentDistrict();
  };

  return (
    <div className="explore-page">
      {toast && <Toast key={toast.id} text={toast.text} onDone={dismissToast} />}
      {cacheOnly ? <CacheOnlyHint status={amapStatus} /> : null}
      <div className="explore-toolbar">
        <select
          className="explore-filter"
          value={provinceName}
          disabled={locating && !provinceName}
          onChange={(e) => {
            const name = e.target.value;
            const firstCity = regions.find((p) => p.name === name)?.cities[0];
            const nextCity = firstCity?.code || "";
            beginManualRegionSwitch(nextCity);
            setProvinceName(name);
            if (nextCity && nextCity === cityCodeRef.current && districtsRef.current.length) {
              districtLoadGenRef.current += 1;
              const nextDistrict = matchDistrictCode(districtsRef.current);
              setDistrictCode(nextDistrict);
              if (nextDistrict === districtCodeRef.current) {
                setStreetName(matchStreetName(streetsRef.current));
                finishRegionSwitch();
              } else {
                setStreetName("");
              }
            } else {
              applyCachedCityFilters(nextCity);
              setCityCode(nextCity);
            }
            if (firstCity) rememberCity(firstCity, name);
          }}
        >
          <option value="">省</option>
          {regions.map((p) => (
            <option key={p.code} value={p.name}>
              {p.name}
            </option>
          ))}
        </select>
        <select
          className="explore-filter"
          value={cityCode}
          disabled={locating && !cityCode}
          onChange={(e) => {
            const code = e.target.value;
            beginManualRegionSwitch(code);
            applyCachedCityFilters(code);
            setCityCode(code);
            const city = cities.find((item) => item.code === code);
            if (city) rememberCity(city, provinceName);
          }}
        >
          {cities.some((c) => c.code === cityCode) ? null : <option value="">市</option>}
          {cities.map((c) => (
            <option key={c.code} value={c.code}>
              {c.name}
            </option>
          ))}
        </select>
        <select
          className="explore-filter"
          value={districtCode}
          disabled={locating && !cityCode}
          onChange={(e) => {
            pendingFocusPoiRef.current = null;
            selectedFocusIdRef.current = null;
            pendingDistrictRef.current = null;
            pendingStreetRef.current = null;
            setAwaitingRegion(false);
            setGpsCenter(null);
            districtLoadGenRef.current += 1;
            setDistrictCode(e.target.value);
            setStreetName("");
            if (!e.target.value) pendingStreetRef.current = "";
          }}
        >
          <option value="">{cityCode ? "全市" : "区"}</option>
          {districts.map((d) => (
            <option key={d.code} value={d.code}>
              {d.name}
            </option>
          ))}
        </select>
        <select
          className="explore-filter"
          value={streetName}
          disabled={!districtCode || (locating && !cityCode)}
          onChange={(e) => {
            pendingFocusPoiRef.current = null;
            selectedFocusIdRef.current = null;
            pendingStreetRef.current = null;
            setAwaitingRegion(false);
            setGpsCenter(null);
            setStreetName(e.target.value);
          }}
        >
          <option value="">{districtCode ? "全部" : "街道"}</option>
          {streets.map((street) => (
            <option key={street.name} value={street.name}>
              {street.name}
            </option>
          ))}
        </select>
        <select
          className="explore-filter explore-filter-kind"
          value={poiKind}
          onChange={(e) => setPoiKind(e.target.value as SpotKind | "all")}
        >
          <option value="all">全部类型</option>
          {availableKinds.map((kind) => (
            <option key={kind.id} value={kind.id}>
              {kind.label}（{kindCounts.get(kind.id)}）
            </option>
          ))}
        </select>
        {distanceOrigin ? (
          <select
            className="explore-filter explore-filter-distance"
            value={String(distanceKmLimit)}
            aria-label="距离筛选"
            onChange={(e) => setDistanceKmLimit(Number(e.target.value))}
          >
            {DISTANCE_FILTER_OPTIONS.map((option) => (
              <option key={option.km} value={String(option.km)}>
                {option.label}
              </option>
            ))}
          </select>
        ) : null}
        <button
          type="button"
          className={`btn explore-locate-btn${gpsCenter && !locating ? " is-located" : ""}`}
          onClick={locateFromToolbar}
          disabled={locating || Boolean(gpsCenter)}
        >
          <span className="explore-locate-text">
            {locating ? "定位中…" : gpsCenter ? "已定位" : "定位当前位置"}
          </span>
        </button>
        {locationError && <span className="explore-location-error muted">{locationError}</span>}
        {recentCities.length > 0 && (
          <div className="explore-recent-cities">
            <span className="muted">最近访问</span>
            {recentCities.map((city) => (
              <button
                key={city.code}
                type="button"
                className={`btn ${city.code === cityCode ? "btn-primary" : ""}`}
                onClick={() => selectRecentCity(city)}
              >
                {city.name}
              </button>
            ))}
          </div>
        )}
      </div>

      {showConsentDialog && (
        <div className="modal-backdrop" role="presentation">
          <div className="card modal location-consent-modal" role="dialog" aria-modal="true">
            <h3>读取当前位置</h3>
            <p>允许读取当前位置，用于推荐你所在区的景点。</p>
            <div className="step-actions">
              <button type="button" className="btn" onClick={denyLocation}>
                暂不
              </button>
              <button type="button" className="btn btn-primary" onClick={grantLocation}>
                同意
              </button>
            </div>
          </div>
        </div>
      )}

      {poiError && (
        <div
          className="card"
          style={{
            padding: 12,
            marginBottom: 16,
            color: "#b00020",
            fontSize: "0.95rem",
            flexShrink: 0,
          }}
        >
          {poiError}
          {!cacheOnly ? (
            <button className="btn" style={{ marginLeft: 12 }} onClick={retryPoiLoad}>
              重新拉取
            </button>
          ) : null}
        </div>
      )}

      <div className="explore-grid">
        <div className="explore-map-wrap">
            {mapEnabled ? (
            <AmapView
              amapKey={amapKey}
              center={center}
              zoom={gpsCenter ? 14 : selectedStreet ? 13 : selectedDistrict ? 12 : 11}
              recenterToken={recenterToken}
              userLocation={gpsCenter}
              userLocationSelected={gpsSelected}
              pois={mapDisplayPois}
              selectedPoiId={selectedPoi?.poi_id}
              onSelectPoi={(poi) => {
                setPanelTab("list");
                void selectPoi(poi);
              }}
              onSelectUserLocation={selectUserLocation}
              onClearPoi={clearPoi}
              onViewChange={handleMapViewChange}
            />
            ) : (
              <div className="map-container card empty-state">
                未配置高德 API Key，地图不可用。下方仍可浏览已缓存景点。
              </div>
            )}
            {!cityCode || awaitingLocatedRegion ? (
              <div className="explore-map-overlay">
                {awaitingLocatedRegion ? "定位中…" : "请选择城市"}
              </div>
            ) : null}
            {availableKinds.length > 0 && (
              <div className="map-kind-legend">
                {availableKinds.map((kind) => (
                  <span
                    key={kind.id}
                    className="map-kind-legend-item"
                    style={{ "--poi-color": kind.color } as CSSProperties}
                  >
                    <span className="kind-dot" />
                    {kind.label}
                  </span>
                ))}
              </div>
            )}
          </div>
        <div className="card explore-routes-panel">
          <div className="sub-tabs explore-panel-tabs">
            <button
              type="button"
              className={`tab-button ${panelTab === "list" && !selectedPoi ? "active" : ""}`}
              onClick={() => {
                setPanelTab("list");
                if (selectedPoi) clearPoi();
              }}
            >
              列表
            </button>
            <button
              type="button"
              className={`tab-button ${panelTab === "qa" ? "active" : ""}`}
              onClick={() => setPanelTab("qa")}
            >
              问答
            </button>
          </div>
          <div className={`explore-panel-layer${panelTab === "qa" ? "" : " is-hidden"}`}>
            <ExploreQaPanel
              hasKey={Boolean(config.llm_api_key?.trim() && config.llm_model?.trim())}
              amapKey={amapKey}
              amapStatus={amapStatus}
              llmStatus={llmStatus}
              provinceName={provinceName}
              cityName={selectedCity?.name || ""}
              cityCode={cityCode}
              districtName={selectedDistrict?.name || ""}
              streetName={streetName}
              selectedPoi={selectedPoi}
              catalogPois={regionPois}
              onFocusPoi={(poi) => {
                setPanelTab("list");
                void applyFocusPoi(poi);
              }}
            />
          </div>
          {panelTab !== "qa" && selectedPoi ? (
            <>
              <div className="explore-poi-header">
                <strong>{selectedPoi.name}</strong>
                <div className="explore-poi-actions">
                  <select
                    aria-label="路线排序"
                    value={routeSort}
                    onChange={(e) => {
                      const next = e.target.value as RouteSortType;
                      setRouteSort(next);
                      void loadRoutes(
                        selectedPoi,
                        false,
                        activeRouteKeyword ?? undefined,
                        next,
                      );
                    }}
                  >
                    {ROUTE_SORT_OPTIONS.map((option) => (
                      <option key={option.value} value={option.value}>
                        {option.label}
                      </option>
                    ))}
                  </select>
                  <button
                    className={`btn ${selectedPoi.favorited ? "btn-primary" : ""}`}
                    onClick={async () => {
                      const favorited = await api.toggleSpotFavorite(selectedPoi);
                      setSelectedPoi({ ...selectedPoi, favorited });
                      await refreshPoiFlags();
                    }}
                  >
                    {selectedPoi.favorited ? "取消收藏" : "收藏"}
                  </button>
                  <button
                    className={`btn ${selectedPoi.visited ? "btn-primary" : ""}`}
                    onClick={async () => {
                      await api.toggleSpotVisited(selectedPoi);
                      await refreshPoiFlags();
                    }}
                  >
                    {selectedPoi.visited ? "取消去过" : "标记去过"}
                  </button>
                </div>
                <div className="explore-poi-facts">
                  {selectedPoi.scenic_level ? <span>等级 {selectedPoi.scenic_level}</span> : null}
                  {selectedPoi.rating.trim() ? <span>评分 {selectedPoi.rating.trim()}</span> : null}
                  {selectedPoi.website ? (
                    <button
                      type="button"
                      className="explore-poi-link"
                      onClick={() => void openExternalUrl(selectedPoi.website)}
                    >
                      官网
                    </button>
                  ) : null}
                  {splitPoiTels(selectedPoi.tel).length ? (
                    <div className="explore-poi-fact">
                      <span className="explore-poi-fact-label">电话</span>
                      <span className="explore-poi-fact-values">
                        {splitPoiTels(selectedPoi.tel).map((tel) => (
                          <a key={tel} href={`tel:${tel}`} className="explore-poi-link">
                            {tel}
                          </a>
                        ))}
                      </span>
                    </div>
                  ) : null}
                  {splitOpenTimes(selectedPoi.open_time).length ? (
                    <div className="explore-poi-fact">
                      <span className="explore-poi-fact-label">开放时间</span>
                      <span className="explore-poi-fact-values explore-poi-hours">
                        {splitOpenTimes(selectedPoi.open_time).map((slot) => (
                          <span key={slot}>{slot}</span>
                        ))}
                      </span>
                    </div>
                  ) : null}
                </div>
              </div>
              {Object.entries(errors).map(([k, v]) => (
                <div key={k} className="muted" style={{ marginBottom: 8, flexShrink: 0 }}>
                  {providerLabel(k)}：{v}
                </div>
              ))}
              {loadingRoutes ? (
                <div className="muted">路线加载中…</div>
              ) : (
                <div className="explore-route-list">
                  {routes.map((route) => (
                    <RouteCard
                      key={route.id}
                      route={route}
                      onFavorite={async () => {
                        await api.toggleRouteFavorite(route);
                        if (selectedPoi) {
                          await loadRoutes(
                            selectedPoi,
                            false,
                            activeRouteKeyword ?? undefined,
                          );
                        }
                      }}
                      onVisited={async () => {
                        await api.toggleRouteVisited(route);
                        if (selectedPoi) {
                          await loadRoutes(
                            selectedPoi,
                            false,
                            activeRouteKeyword ?? undefined,
                          );
                        }
                      }}
                    />
                  ))}
                  {!routes.length && !loadingRoutes && (
                    <div className="empty-state">
                      <p>
                        {Object.keys(errors).length
                          ? "未能从路线平台获取结果"
                          : "暂无匹配的徒步路线"}
                      </p>
                      <p className="muted" style={{ fontSize: "0.9rem", marginTop: 8 }}>
                        {Object.keys(errors).length
                          ? "这不代表该地点一定没有路线，可能是两步路暂时无法访问。可重新搜索，或到「路线」页手动搜索。"
                          : "可尝试重新搜索，或到「路线」页用更宽泛的关键词搜索。"}
                      </p>
                      <button
                        className="btn"
                        style={{ marginTop: 12 }}
                        onClick={() => loadRoutes(selectedPoi, true)}
                      >
                        重新搜索
                      </button>
                    </div>
                  )}
                </div>
              )}
            </>
          ) : panelTab !== "qa" ? (
            <>
              <div className="explore-poi-header">
                <strong>
                  {awaitingLocatedRegion
                    ? "定位中…"
                    : loadingPois && !visiblePois.length
                      ? `${poiListTitle} · 加载中…`
                      : `${poiListTitle} · ${visiblePois.length} 个景点`}
                </strong>
              </div>
              {awaitingLocatedRegion ? (
                <div className="empty-state">正在定位…</div>
              ) : loadingPois && !visiblePois.length ? (
                <div className="empty-state">正在加载景点…</div>
              ) : visiblePois.length ? (
                <div className="explore-route-list">
                  {visiblePois.map((poi) => (
                    <ExplorePoiItem
                      key={poi.poi_id}
                      poi={poi}
                      amapKey={amapKey}
                      onSelect={selectPoi}
                    />
                  ))}
                </div>
              ) : (
                <div className="empty-state">
                  {streetName
                    ? "当前街道暂无景点数据"
                    : districtCode
                      ? "当前区县暂无景点数据"
                      : cacheOnly
                        ? "当前城市没有缓存景点"
                        : "当前城市暂无景点数据"}
                </div>
              )}
            </>
          ) : null}
        </div>
      </div>
    </div>
  );
}
