import { useCallback, useEffect, useState } from "react";
import { api } from "../api";
import { toNormalizedRoute } from "../routeDetail";
import type { PoiRecord, RouteRecord, SpotRecord } from "../types";
import { NotesPanel } from "./NotesPanel";
import { RouteCard } from "./RouteCard";
import { SpotCard } from "./SpotCard";

type SubTab = "spots" | "routes";

function landingSubTab(spotCount: number, routeCount: number): SubTab {
  return spotCount === 0 && routeCount > 0 ? "routes" : "spots";
}

function spotToPoi(spot: SpotRecord): PoiRecord {
  return {
    poi_id: spot.poi_id,
    name: spot.name,
    city_code: "",
    city_name: spot.city_name,
    province_name: spot.province_name,
    latitude: 0,
    longitude: 0,
    address: "",
    types: "",
    cover_url: spot.cover_url,
    favorited: spot.favorited,
    visited: spot.visited,
    spot_id: spot.id,
  };
}

function selectedStyle(selected: boolean) {
  return selected
    ? { outline: "2px solid var(--color-primary)", borderRadius: 14 }
    : undefined;
}

export function FavoritesPage({ active = true }: { active?: boolean }) {
  const [subTab, setSubTab] = useState<SubTab>("spots");
  const [spots, setSpots] = useState<SpotRecord[]>([]);
  const [routes, setRoutes] = useState<RouteRecord[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [ready, setReady] = useState(false);

  const load = useCallback(async () => {
    const [nextSpots, nextRoutes] = await Promise.all([
      api.getSpotRecords("favorites"),
      api.getRouteRecords("favorites"),
    ]);
    setSpots(nextSpots);
    setRoutes(nextRoutes);
    return { spots: nextSpots, routes: nextRoutes };
  }, []);

  useEffect(() => {
    if (!active) {
      setReady(false);
      return;
    }
    let cancelled = false;
    (async () => {
      const result = await load();
      if (cancelled) return;
      setSubTab(landingSubTab(result.spots.length, result.routes.length));
      setSelectedId(null);
      setReady(true);
    })().catch(console.error);
    return () => {
      cancelled = true;
    };
  }, [active, load]);

  const unfavoriteSpot = async (spot: SpotRecord) => {
    await api.toggleSpotFavorite(spotToPoi(spot));
    if (selectedId === spot.id) setSelectedId(null);
    await load();
  };

  const toggleSpotVisited = async (spot: SpotRecord) => {
    await api.toggleSpotVisited(spotToPoi(spot));
    await load();
  };

  const unfavoriteRoute = async (route: RouteRecord) => {
    await api.toggleRouteFavorite(toNormalizedRoute(route));
    if (selectedId === route.id) setSelectedId(null);
    await load();
  };

  const toggleRouteVisited = async (route: RouteRecord) => {
    await api.toggleRouteVisited(toNormalizedRoute(route));
    await load();
  };

  if (!ready) return null;

  return (
    <div>
      <div className="sub-tabs">
        <button
          className={`tab-button ${subTab === "spots" ? "active" : ""}`}
          onClick={() => {
            setSubTab("spots");
            setSelectedId(null);
          }}
        >
          自然景点
        </button>
        <button
          className={`tab-button ${subTab === "routes" ? "active" : ""}`}
          onClick={() => {
            setSubTab("routes");
            setSelectedId(null);
          }}
        >
          路线
        </button>
      </div>

      <div className="grid-2">
        <div className="card" style={{ padding: 16 }}>
          {subTab === "spots" ? (
            spots.length ? (
              <div className="route-list">
                {spots.map((spot) => (
                  <div
                    key={spot.id}
                    className="selectable-item"
                    style={selectedStyle(selectedId === spot.id)}
                    onClick={() => setSelectedId(spot.id)}
                  >
                    <SpotCard
                      spot={spot}
                      onFavorite={() => unfavoriteSpot(spot).catch(console.error)}
                      onVisited={() => toggleSpotVisited(spot).catch(console.error)}
                    />
                  </div>
                ))}
              </div>
            ) : (
              <div className="empty-state">暂无收藏的景点</div>
            )
          ) : routes.length ? (
            <div className="route-list">
              {routes.map((route) => {
                const normalized = toNormalizedRoute(route);
                return (
                  <div
                    key={route.id}
                    className="selectable-item"
                    style={selectedStyle(selectedId === route.id)}
                    onClick={() => setSelectedId(route.id)}
                  >
                    <RouteCard
                      route={normalized}
                      onFavorite={() => unfavoriteRoute(route).catch(console.error)}
                      onVisited={() => toggleRouteVisited(route).catch(console.error)}
                    />
                  </div>
                );
              })}
            </div>
          ) : (
            <div className="empty-state">暂无收藏的路线</div>
          )}
        </div>

        <div className="card" style={{ padding: 16 }}>
          {selectedId ? (
            <NotesPanel
              entityType={subTab === "spots" ? "spot" : "route"}
              entityId={selectedId}
            />
          ) : (
            <div className="empty-state">选择一条收藏记录添加备注</div>
          )}
        </div>
      </div>
    </div>
  );
}
