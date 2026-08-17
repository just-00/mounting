import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, providerLabel } from "../api";
import { openRouteDetail } from "../routeDetail";
import type { AppConfig, NormalizedRoute, PoiRecord, ProvinceRef } from "../types";
import { AmapView } from "./AmapView";
import { RouteCard } from "./RouteCard";
import { RouteDetailModal } from "./RouteDetailModal";

interface Props {
  config: AppConfig;
  active?: boolean;
}

function buildRouteKeywords(poi: PoiRecord): string[] {
  const shortName = poi.name
    .replace(/(自然保护区|保护区|国家森林公园|公园|景区|风景区)$/u, "")
    .trim();
  const candidates = [
    `${poi.name} ${poi.city_name}`,
    poi.name,
    shortName !== poi.name ? shortName : "",
    shortName ? `${shortName} ${poi.city_name}` : "",
    poi.city_name,
  ];
  return [...new Set(candidates.filter(Boolean))];
}

function validPois(pois: PoiRecord[]) {
  return pois.filter((poi) => poi.latitude !== 0 || poi.longitude !== 0);
}

export function ExplorePage({ config, active = true }: Props) {
  const [regions, setRegions] = useState<ProvinceRef[]>([]);
  const [provinceName, setProvinceName] = useState("");
  const [cityCode, setCityCode] = useState("");
  const [cityCenter, setCityCenter] = useState<[number, number]>([116.397428, 39.90923]);
  const [pois, setPois] = useState<PoiRecord[]>([]);
  const [selectedPoi, setSelectedPoi] = useState<PoiRecord | null>(null);
  const [routes, setRoutes] = useState<NormalizedRoute[]>([]);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [loadingPois, setLoadingPois] = useState(false);
  const [poiError, setPoiError] = useState<string | null>(null);
  const [loadingRoutes, setLoadingRoutes] = useState(false);
  const [detailRoute, setDetailRoute] = useState<NormalizedRoute | null>(null);
  const [activeRouteKeyword, setActiveRouteKeyword] = useState<string | null>(null);
  const [fetchingPois, setFetchingPois] = useState(false);
  const refreshTimerRef = useRef<number | null>(null);
  const cityCodeRef = useRef(cityCode);

  useEffect(() => {
    cityCodeRef.current = cityCode;
  }, [cityCode]);

  const refreshPoisFromDb = useCallback(async () => {
    if (!cityCodeRef.current) return;
    const list = validPois(await api.getPoisByCity(cityCodeRef.current));
    setPois(list);
    if (list.length) {
      setPoiError(null);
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

    const unsubs: Array<() => void> = [];
    listen<{ cityCode?: string }>("poi-city-progress", (event) => {
      if (event.payload.cityCode === cityCode) {
        schedulePoiRefresh();
      }
    }).then((u) => unsubs.push(u));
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
    }).then((u) => unsubs.push(u));
    listen<{ cityCode?: string; error?: string }>("poi-city-error", (event) => {
      if (event.payload.cityCode !== cityCode) return;
      setFetchingPois(false);
      setPoiError(event.payload.error || "拉取景点失败");
      refreshPoisFromDb().catch(console.error);
    }).then((u) => unsubs.push(u));

    return () => {
      unsubs.forEach((u) => u());
    };
  }, [cityCode, refreshPoisFromDb, schedulePoiRefresh]);

  useEffect(() => {
    api.getRegions().then((data) => {
      setRegions(data.provinces);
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

  const center = useMemo<[number, number]>(() => {
    if (selectedPoi) return [selectedPoi.longitude, selectedPoi.latitude];
    return cityCenter;
  }, [selectedPoi, cityCenter]);

  useEffect(() => {
    if (!cityCode) return;

    let cancelled = false;
    (async () => {
      setLoadingPois(true);
      setFetchingPois(false);
      setPoiError(null);
      setPois([]);
      setSelectedPoi(null);
      setRoutes([]);

      try {
        const nextCenter = await api.getCityCenter(cityCode);
        if (!cancelled) setCityCenter(nextCenter);
      } catch {
        // Keep previous center if geocode fails.
      }

      try {
        const list = validPois(await api.getPoisByCity(cityCode));
        if (!cancelled) {
          setPois(list);
          if (list.length) {
            setPoiError(null);
          }
        }
        const count = await api.ensureCityPoi(cityCode);
        if (!cancelled && count === 0) {
          setFetchingPois(true);
        }
      } catch (err) {
        if (!cancelled) {
          setPoiError(String(err));
          setPois([]);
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
  ) => {
    setLoadingRoutes(true);
    try {
      const keywords = keywordOverride ? [keywordOverride] : buildRouteKeywords(poi);
      let lastResult: Awaited<ReturnType<typeof api.searchRoutes>> = {
        routes: [],
        provider_errors: {},
        pagination: {},
      };

      if (keywordOverride) {
        const result = await api.searchRoutes(keywordOverride, forceRefresh);
        setRoutes(result.routes);
        setErrors(result.provider_errors);
        setActiveRouteKeyword(keywordOverride);
        return;
      }

      for (const keyword of keywords) {
        const result = await api.searchRoutes(keyword, forceRefresh);
        lastResult = result;
        if (result.routes.length) {
          setRoutes(result.routes);
          setErrors(result.provider_errors);
          setActiveRouteKeyword(keyword);
          return;
        }
      }

      setRoutes([]);
      setErrors(lastResult.provider_errors);
      setActiveRouteKeyword(null);
    } catch (err) {
      console.error(err);
      setRoutes([]);
      setErrors({ "2bulu": String(err) });
    } finally {
      setLoadingRoutes(false);
    }
  };

  const selectPoi = async (poi: PoiRecord) => {
    const latest = pois.find((p) => p.poi_id === poi.poi_id) ?? poi;
    setSelectedPoi(latest);
    await loadRoutes(latest);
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
          }}
        >
          {regions.map((p) => (
            <option key={p.code} value={p.name}>
              {p.name}
            </option>
          ))}
        </select>
        <select value={cityCode} onChange={(e) => setCityCode(e.target.value)}>
          {cities.map((c) => (
            <option key={c.code} value={c.code}>
              {c.name}
            </option>
          ))}
        </select>
        {loadingPois && <span className="muted">景点加载中…</span>}
        {!loadingPois && fetchingPois && (
          <span className="muted">正在拉取景点 ({pois.length})…</span>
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
          <AmapView
            amapKey={config.amap_key}
            center={center}
            zoom={11}
            pois={pois}
            selectedPoiId={selectedPoi?.poi_id}
            onSelectPoi={selectPoi}
          />
        ) : (
          <div className="map-container" aria-hidden />
        )}
        <div className="card explore-routes-panel">
          {selectedPoi ? (
            <>
              <div className="explore-poi-header">
                <strong>{selectedPoi.name}</strong>
                <div className="explore-poi-actions">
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
                    className="btn"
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
                      onOpenDetail={() => openRouteDetail(route, setDetailRoute)}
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
            <div className="empty-state">
              {loadingPois
                ? "正在加载景点…"
                : fetchingPois
                  ? `正在拉取景点，已加载 ${pois.length} 个…`
                : pois.length
                  ? "点击地图上的景点查看路线"
                  : "当前城市暂无景点数据"}
            </div>
          )}
        </div>
      </div>

      {active && detailRoute && (
        <RouteDetailModal route={detailRoute} onClose={() => setDetailRoute(null)} />
      )}
    </div>
  );
}
