import { useEffect, useState } from "react";
import { api } from "../api";
import { openRouteDetail } from "../routeDetail";
import type { NormalizedRoute, PoiRecord, RouteRecord, SpotRecord } from "../types";
import { NotesPanel } from "./NotesPanel";
import { RouteCard } from "./RouteCard";
import { RouteDetailModal } from "./RouteDetailModal";
import { SpotCard } from "./SpotCard";

type SubTab = "spots" | "routes";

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

function routeRecordToNormalized(route: RouteRecord): NormalizedRoute {
  return {
    id: `${route.provider}:${route.external_id}`,
    provider: route.provider,
    external_id: route.external_id,
    title: route.title,
    distance: route.distance,
    elevation_gain: route.elevation_gain,
    duration: route.duration,
    difficulty: route.difficulty,
    cover_url: route.cover_url,
    track_preview_url: route.track_preview_url,
    source_url: route.source_url,
    popularity: null,
    favorited: route.favorited,
    visited: route.visited,
    route_id: route.id,
  };
}

function selectedStyle(selected: boolean) {
  return selected
    ? { outline: "2px solid var(--color-primary)", borderRadius: 14 }
    : undefined;
}

export function FavoritesPage() {
  const [subTab, setSubTab] = useState<SubTab>("spots");
  const [spots, setSpots] = useState<SpotRecord[]>([]);
  const [routes, setRoutes] = useState<RouteRecord[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [detailRoute, setDetailRoute] = useState<NormalizedRoute | null>(null);

  const load = async () => {
    setSpots(await api.getSpotRecords("favorites"));
    setRoutes(await api.getRouteRecords("favorites"));
  };

  useEffect(() => {
    load().catch(console.error);
  }, []);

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
    await api.toggleRouteFavorite(routeRecordToNormalized(route));
    if (selectedId === route.id) setSelectedId(null);
    await load();
  };

  const toggleRouteVisited = async (route: RouteRecord) => {
    await api.toggleRouteVisited(routeRecordToNormalized(route));
    await load();
  };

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
                const normalized = routeRecordToNormalized(route);
                return (
                  <div
                    key={route.id}
                    style={selectedStyle(selectedId === route.id)}
                    onClick={() => setSelectedId(route.id)}
                  >
                    <RouteCard
                      route={normalized}
                      onFavorite={() => unfavoriteRoute(route).catch(console.error)}
                      onVisited={() => toggleRouteVisited(route).catch(console.error)}
                      onOpenDetail={() => openRouteDetail(normalized, setDetailRoute)}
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

      {detailRoute && (
        <RouteDetailModal route={detailRoute} onClose={() => setDetailRoute(null)} />
      )}
    </div>
  );
}
