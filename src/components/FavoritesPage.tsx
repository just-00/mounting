import { useEffect, useState } from "react";
import { api } from "../api";
import type { NormalizedRoute, PoiRecord, RouteRecord, SpotRecord } from "../types";
import { NotesPanel } from "./NotesPanel";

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

export function FavoritesPage() {
  const [subTab, setSubTab] = useState<SubTab>("spots");
  const [spots, setSpots] = useState<SpotRecord[]>([]);
  const [routes, setRoutes] = useState<RouteRecord[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);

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

  const unfavoriteRoute = async (route: RouteRecord) => {
    await api.toggleRouteFavorite(routeRecordToNormalized(route));
    if (selectedId === route.id) setSelectedId(null);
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
          {subTab === "spots"
            ? spots.map((spot) => (
                <div
                  key={spot.id}
                  style={{
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "space-between",
                    gap: 12,
                    padding: "12px 0",
                    borderBottom: "1px solid var(--color-border)",
                  }}
                >
                  <div
                    style={{ flex: 1, cursor: "pointer" }}
                    onClick={() => setSelectedId(spot.id)}
                  >
                    <strong>{spot.name}</strong>
                    <div className="muted">
                      {spot.province_name} · {spot.city_name}
                    </div>
                  </div>
                  <button
                    className="btn"
                    onClick={() => unfavoriteSpot(spot).catch(console.error)}
                  >
                    取消收藏
                  </button>
                </div>
              ))
            : routes.map((route) => (
                <div
                  key={route.id}
                  style={{
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "space-between",
                    gap: 12,
                    padding: "12px 0",
                    borderBottom: "1px solid var(--color-border)",
                  }}
                >
                  <div
                    style={{ flex: 1, cursor: "pointer" }}
                    onClick={() => setSelectedId(route.id)}
                  >
                    <strong>{route.title}</strong>
                  </div>
                  <button
                    className="btn"
                    onClick={() => unfavoriteRoute(route).catch(console.error)}
                  >
                    取消收藏
                  </button>
                </div>
              ))}
          {!spots.length && subTab === "spots" && (
            <div className="empty-state">暂无收藏的景点</div>
          )}
          {!routes.length && subTab === "routes" && (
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
