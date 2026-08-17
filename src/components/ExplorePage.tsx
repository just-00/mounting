import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, providerLabel } from "../api";
import { classifyPoi, getSpotKindOption, isSecondaryPoiName, SPOT_KIND_OPTIONS, type SpotKind } from "../poiKind";
import type { AppConfig, DistrictRef, NormalizedRoute, PoiRecord, ProvinceRef } from "../types";
import { AmapView } from "./AmapView";
import { RouteCard } from "./RouteCard";

interface Props {
  config: AppConfig;
  active?: boolean;
}

function citySearchNames(poi: PoiRecord): string[] {
  const full = poi.city_name.trim();
  const short = full.replace(/市$/u, "").trim();
  return [...new Set([short, full].filter((name) => name.length >= 2))];
}

function buildRouteKeywords(poi: PoiRecord): string[] {
  const shortName = poi.name
    .replace(/(自然保护区|保护区|国家森林公园|公园|景区|风景区)$/u, "")
    .trim();
  const names = [...new Set([poi.name, shortName].filter(Boolean))];
  const cities = citySearchNames(poi);
  const candidates: string[] = [];
  for (const name of names) {
    for (const city of cities) {
      candidates.push(`${name} ${city}`);
    }
  }
  for (const name of names) {
    candidates.push(name);
  }
  return [...new Set(candidates)];
}

function routeMatchesPoiPlace(route: NormalizedRoute, poi: PoiRecord): boolean {
  const tokens = citySearchNames(poi);
  const haystack = `${route.location ?? ""} ${route.title}`;
  return tokens.some((token) => haystack.includes(token));
}

function validPois(pois: PoiRecord[]) {
  return pois.filter((poi) => poi.latitude !== 0 || poi.longitude !== 0);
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
const RECENT_CITIES_KEY = "mounting.recentExploreCities";
const RECENT_CITIES_MAX = 2;
const ROUTE_SORT_OPTIONS = [
  { value: "0", label: "综合排名" },
  { value: "2", label: "轨迹时间" },
] as const;
type RouteSortType = (typeof ROUTE_SORT_OPTIONS)[number]["value"];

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

function poiDistrictCode(poi: PoiRecord, districts: DistrictRef[]): string | null {
  if (!districts.length) return null;
  const byName = [...districts].sort((a, b) => b.name.length - a.name.length);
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

function poisCentroid(pois: PoiRecord[]): [number, number] | null {
  const points = pois.filter((poi) => poi.latitude !== 0 || poi.longitude !== 0);
  if (!points.length) return null;
  const lngs = points.map((poi) => poi.longitude).sort((a, b) => a - b);
  const lats = points.map((poi) => poi.latitude).sort((a, b) => a - b);
  const mid = Math.floor(points.length / 2);
  return [lngs[mid], lats[mid]];
}

function coverCandidates(poi: PoiRecord, amapKey: string): string[] {
  const urls: string[] = [];
  const cover = poi.cover_url.trim();
  const key = amapKey.trim();
  if (cover) {
    urls.push(cover);
    if (cover.startsWith("http://")) {
      urls.push(`https://${cover.slice("http://".length)}`);
    }
  }
  if (key && (poi.longitude !== 0 || poi.latitude !== 0)) {
    const params = new URLSearchParams({
      location: `${poi.longitude},${poi.latitude}`,
      zoom: "14",
      size: "216*168",
      scale: "2",
      key,
    });
    urls.push(`https://restapi.amap.com/v3/staticmap?${params.toString()}`);
  }
  return [...new Set(urls)];
}

function ExplorePoiItem({
  poi,
  amapKey,
  onSelect,
}: {
  poi: PoiRecord;
  amapKey: string;
  onSelect: (poi: PoiRecord) => void;
}) {
  const kind = getSpotKindOption(classifyPoi(poi));
  const [thumb, setThumb] = useState<string | null>(() => coverCandidates(poi, amapKey)[0] ?? null);
  const candidatesRef = useRef(coverCandidates(poi, amapKey));

  useEffect(() => {
    const next = coverCandidates(poi, amapKey);
    candidatesRef.current = next;
    setThumb(next[0] ?? null);
  }, [amapKey, poi.cover_url, poi.latitude, poi.longitude, poi.poi_id]);

  return (
    <button type="button" className="explore-poi-item" onClick={() => onSelect(poi)}>
      {thumb ? (
        <img
          src={thumb}
          alt=""
          onError={() => {
            const [, ...rest] = candidatesRef.current;
            candidatesRef.current = rest;
            setThumb(rest[0] ?? null);
          }}
        />
      ) : (
        <div className="explore-poi-thumb" style={{ color: kind.color }}>
          {kind.label}
        </div>
      )}
      <div>
        <strong>{poi.name}</strong>
        <div className="explore-poi-kind" style={{ "--poi-color": kind.color } as CSSProperties}>
          <span className="kind-dot" />
          {kind.label}
        </div>
        <div className="muted">
          {poi.address || `${poi.province_name} · ${poi.city_name}`}
        </div>
      </div>
    </button>
  );
}

export function ExplorePage({ config, active = true }: Props) {
  const [regions, setRegions] = useState<ProvinceRef[]>([]);
  const [provinceName, setProvinceName] = useState("");
  const [cityCode, setCityCode] = useState("");
  const [districtCode, setDistrictCode] = useState("");
  const [poiKind, setPoiKind] = useState<SpotKind | "all">("all");
  const [districts, setDistricts] = useState<DistrictRef[]>([]);
  const [cityCenter, setCityCenter] = useState<[number, number]>([116.397428, 39.90923]);
  const [cityCenterCode, setCityCenterCode] = useState("");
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
  const [fetchingPois, setFetchingPois] = useState(false);
  const refreshTimerRef = useRef<number | null>(null);
  const cityCodeRef = useRef(cityCode);
  const cityCenterCodeRef = useRef(cityCenterCode);
  const poiCacheRef = useRef(new Map<string, PoiRecord[]>());
  const routesRequestRef = useRef(0);

  useEffect(() => {
    cityCodeRef.current = cityCode;
  }, [cityCode]);

  useEffect(() => {
    cityCenterCodeRef.current = cityCenterCode;
  }, [cityCenterCode]);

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

  const schedulePoiRefresh = useCallback(() => {
    if (refreshTimerRef.current !== null) {
      window.clearTimeout(refreshTimerRef.current);
    }
    refreshTimerRef.current = window.setTimeout(() => {
      refreshTimerRef.current = null;
      refreshPoisFromDb().catch(console.error);
    }, 3000);
  }, [refreshPoisFromDb]);

  useEffect(() => {
    return () => {
      if (refreshTimerRef.current !== null) {
        window.clearTimeout(refreshTimerRef.current);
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
      }),
    );
    track(
      listen<{ cityCode?: string }>("poi-city-done", (event) => {
        if (event.payload.cityCode !== cityCode) return;
        if (refreshTimerRef.current !== null) {
          window.clearTimeout(refreshTimerRef.current);
          refreshTimerRef.current = null;
        }
        setFetchingPois(false);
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
        if (event.payload.cityCode !== cityCode) return;
        setFetchingPois(false);
        setPoiError(event.payload.error || "拉取景点失败");
        refreshPoisFromDb().catch(console.error);
      }),
    );

    return () => {
      disposed = true;
      unsubs.forEach((u) => u());
    };
  }, [cityCode, refreshPoisFromDb, schedulePoiRefresh]);

  useEffect(() => {
    api.getRegions().then((data) => {
      setRegions(data.provinces);
      const recents = loadRecentCities();
      const last = recents[recents.length - 1];
      const lastProvince = last
        ? data.provinces.find((province) => province.name === last.provinceName)
        : undefined;
      const lastCity = lastProvince?.cities.find((city) => city.code === last?.code);
      if (lastProvince && lastCity) {
        setProvinceName(lastProvince.name);
        setCityCode(lastCity.code);
        return;
      }
      const first = data.provinces[0];
      if (first) {
        setProvinceName(first.name);
        setCityCode(first.cities[0]?.code || "");
      }
    });
  }, []);

  const cities = useMemo(
    () => regions.find((p) => p.name === provinceName)?.cities || [],
    [regions, provinceName],
  );

  const selectedDistrict = useMemo(
    () => districts.find((d) => d.code === districtCode) || null,
    [districts, districtCode],
  );

  const selectedCity = useMemo(
    () => cities.find((c) => c.code === cityCode) || null,
    [cities, cityCode],
  );

  const poiListTitle = selectedDistrict?.name || selectedCity?.name || "当前区域";

  const cityPois = useMemo(() => {
    const primary = pois.filter((poi) => !isSecondaryPoiName(poi.name));
    if (cityCenterCode !== cityCode) return primary;
    return primary.filter(
      (poi) =>
        distanceKm(cityCenter[0], cityCenter[1], poi.longitude, poi.latitude) <= CITY_POI_MAX_KM,
    );
  }, [pois, cityCenter, cityCenterCode, cityCode]);

  const regionPois = useMemo(() => {
    if (!districtCode) return cityPois;
    return cityPois.filter((poi) => poiDistrictCode(poi, districts) === districtCode);
  }, [cityPois, districtCode, districts]);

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

  const visiblePois = useMemo(() => {
    if (poiKind === "all") return regionPois;
    return regionPois.filter((poi) => classifyPoi(poi) === poiKind);
  }, [regionPois, poiKind]);

  const center = useMemo<[number, number]>(() => {
    if (selectedDistrict) return selectedDistrict.center;
    return cityCenter;
  }, [selectedDistrict, cityCenter]);

  useEffect(() => {
    if (poiKind !== "all" && !(kindCounts.get(poiKind) ?? 0)) {
      setPoiKind("all");
    }
  }, [kindCounts, poiKind]);

  useEffect(() => {
    setDistrictCode("");
    setPoiKind("all");
    setDistricts([]);
    if (!cityCode) return;

    let cancelled = false;
    api
      .getCityDistricts(cityCode)
      .then((list) => {
        if (!cancelled) setDistricts(list);
      })
      .catch(console.error);

    return () => {
      cancelled = true;
    };
  }, [cityCode]);

  useEffect(() => {
    if (!selectedPoi) return;
    if (districtCode && !visiblePois.some((poi) => poi.poi_id === selectedPoi.poi_id)) {
      routesRequestRef.current += 1;
      setSelectedPoi(null);
      setRoutes([]);
      setErrors({});
      setActiveRouteKeyword(null);
      setLoadingRoutes(false);
    }
  }, [districtCode, selectedPoi, visiblePois]);

  useEffect(() => {
    if (!cityCode) return;

    let cancelled = false;
    const code = cityCode;
    (async () => {
      setFetchingPois(false);
      setPoiError(null);
      routesRequestRef.current += 1;
      setSelectedPoi(null);
      setRoutes([]);
      setErrors({});
      setActiveRouteKeyword(null);
      setLoadingRoutes(false);

      const cached = poiCacheRef.current.get(code);
      if (cached?.length) {
        setPois(cached);
        setLoadingPois(false);
        const derived = poisCentroid(cached);
        if (derived) {
          setCityCenter(derived);
          setCityCenterCode(code);
        }
      } else {
        setPois([]);
        setLoadingPois(true);
      }

      try {
        const listPromise = api.getPoisByCity(code);
        const centerPromise = api.getCityCenter(code).catch(() => null);
        const ensurePromise = api.ensureCityPoi(code);

        const list = validPois(await listPromise);
        if (cancelled) return;
        poiCacheRef.current.set(code, list);
        setPois(list);
        if (list.length) {
          setPoiError(null);
          const derived = poisCentroid(list);
          if (derived) {
            setCityCenter(derived);
            setCityCenterCode(code);
          }
        }
        setLoadingPois(false);

        const networkCenter = await centerPromise;
        if (cancelled) return;
        if (networkCenter) {
          setCityCenter(networkCenter);
          setCityCenterCode(code);
        }

        const count = await ensurePromise;
        if (!cancelled && count === 0 && !list.length) {
          setFetchingPois(true);
        }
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
  }, [cityCode]);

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

      if (keywordOverride) {
        const result = await api.searchRoutes(keywordOverride, forceRefresh, undefined, sortType);
        if (requestId !== routesRequestRef.current) return;
        const routes = result.routes.filter((route) => routeMatchesPoiPlace(route, poi));
        setRoutes(routes);
        setErrors(result.provider_errors);
        setActiveRouteKeyword(keywordOverride);
        return;
      }

      for (const keyword of keywords) {
        const result = await api.searchRoutes(keyword, forceRefresh, undefined, sortType);
        if (requestId !== routesRequestRef.current) return;
        const routes = result.routes.filter((route) => routeMatchesPoiPlace(route, poi));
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

  const selectPoi = async (poi: PoiRecord) => {
    const latest = pois.find((p) => p.poi_id === poi.poi_id) ?? poi;
    setSelectedPoi(latest);
    await loadRoutes(latest);
  };

  const clearPoi = () => {
    routesRequestRef.current += 1;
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
    if (!cityCode) return;
    setPoiError(null);
    setFetchingPois(true);
    try {
      await api.ensureCityPoi(cityCode, true);
    } catch (err) {
      setPoiError(String(err));
      setFetchingPois(false);
    }
  };

  const rememberCity = (city: { code: string; name: string }, province: string) => {
    if (!city.code) return;
    setRecentCities((prev) => {
      const next = pushRecentCity(prev, {
        code: city.code,
        name: city.name,
        provinceName: province,
      });
      saveRecentCities(next);
      return next;
    });
  };

  const selectRecentCity = (city: RecentCity) => {
    setProvinceName(city.provinceName);
    setCityCode(city.code);
    setDistrictCode("");
    rememberCity(city, city.provinceName);
  };

  return (
    <div className="explore-page">
      <div className="explore-toolbar">
        <select
          value={provinceName}
          onChange={(e) => {
            const name = e.target.value;
            setProvinceName(name);
            const firstCity = regions.find((p) => p.name === name)?.cities[0];
            setCityCode(firstCity?.code || "");
            if (firstCity) rememberCity(firstCity, name);
          }}
        >
          {regions.map((p) => (
            <option key={p.code} value={p.name}>
              {p.name}
            </option>
          ))}
        </select>
        <select
          value={cityCode}
          onChange={(e) => {
            const code = e.target.value;
            setCityCode(code);
            setDistrictCode("");
            const city = cities.find((item) => item.code === code);
            if (city) rememberCity(city, provinceName);
          }}
        >
          {cities.map((c) => (
            <option key={c.code} value={c.code}>
              {c.name}
            </option>
          ))}
        </select>
        <select value={districtCode} onChange={(e) => setDistrictCode(e.target.value)}>
          <option value="">全市</option>
          {districts.map((d) => (
            <option key={d.code} value={d.code}>
              {d.name}
            </option>
          ))}
        </select>
        <select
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
        {loadingPois && <span className="muted">景点加载中…</span>}
        {!loadingPois && fetchingPois && (
          <span className="muted">正在拉取景点 ({pois.length})…</span>
        )}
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
          <button className="btn" style={{ marginLeft: 12 }} onClick={retryPoiLoad}>
            重新拉取
          </button>
        </div>
      )}

      <div className="explore-grid">
        {active ? (
          <div className="explore-map-wrap">
            <AmapView
              amapKey={config.amap_key}
              center={center}
              zoom={selectedDistrict ? 12 : 11}
              pois={visiblePois}
              selectedPoiId={selectedPoi?.poi_id}
              onSelectPoi={selectPoi}
              onClearPoi={clearPoi}
            />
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
        ) : (
          <div className="map-container" aria-hidden />
        )}
        <div className="card explore-routes-panel">
          {selectedPoi ? (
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
          ) : (
            <>
              <div className="explore-poi-header">
                <strong>
                  {poiListTitle} · {visiblePois.length} 个景点
                </strong>
              </div>
              {loadingPois && !visiblePois.length ? (
                <div className="empty-state">正在加载景点…</div>
              ) : visiblePois.length ? (
                <div className="explore-route-list">
                  {visiblePois.map((poi) => (
                    <ExplorePoiItem
                      key={poi.poi_id}
                      poi={poi}
                      amapKey={config.amap_key}
                      onSelect={selectPoi}
                    />
                  ))}
                  {fetchingPois && (
                    <div className="muted" style={{ padding: "4px 2px 8px" }}>
                      正在拉取更多景点…
                    </div>
                  )}
                </div>
              ) : (
                <div className="empty-state">
                  {fetchingPois
                    ? `正在拉取景点，已加载 ${pois.length} 个…`
                    : districtCode
                      ? "当前区县暂无景点数据"
                      : "当前城市暂无景点数据"}
                </div>
              )}
            </>
          )}
        </div>
      </div>
    </div>
  );
}
