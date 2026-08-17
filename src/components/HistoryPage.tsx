import { useCallback, useEffect, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { api } from "../api";
import { toNormalizedRoute } from "../routeDetail";
import type { MediaRecord, PoiRecord, RouteRecord, SpotRecord } from "../types";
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

export function HistoryPage({ active = true }: { active?: boolean }) {
  const [subTab, setSubTab] = useState<SubTab>("spots");
  const [spots, setSpots] = useState<SpotRecord[]>([]);
  const [routes, setRoutes] = useState<RouteRecord[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [media, setMedia] = useState<MediaRecord[]>([]);
  const [ready, setReady] = useState(false);

  const load = useCallback(async () => {
    const [nextSpots, nextRoutes] = await Promise.all([
      api.getSpotRecords("history"),
      api.getRouteRecords("history"),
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

  useEffect(() => {
    if (!selectedId) return;
    const entityType = subTab === "spots" ? "spot" : "route";
    api.getMedia(entityType, selectedId).then(setMedia).catch(console.error);
  }, [selectedId, subTab]);

  const toggleSpotFavorite = async (spot: SpotRecord) => {
    await api.toggleSpotFavorite(spotToPoi(spot));
    await load();
  };

  const toggleSpotVisited = async (spot: SpotRecord) => {
    await api.toggleSpotVisited(spotToPoi(spot));
    if (selectedId === spot.id) setSelectedId(null);
    await load();
  };

  const toggleRouteFavorite = async (route: RouteRecord) => {
    await api.toggleRouteFavorite(toNormalizedRoute(route));
    await load();
  };

  const toggleRouteVisited = async (route: RouteRecord) => {
    await api.toggleRouteVisited(toNormalizedRoute(route));
    if (selectedId === route.id) setSelectedId(null);
    await load();
  };

  const uploadMedia = async () => {
    if (!selectedId) return;
    if (subTab === "spots") {
      await api.uploadSpotMedia(selectedId);
    } else {
      await api.uploadRouteMedia(selectedId);
    }
    const entityType = subTab === "spots" ? "spot" : "route";
    setMedia(await api.getMedia(entityType, selectedId));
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
                      onFavorite={() => toggleSpotFavorite(spot).catch(console.error)}
                      onVisited={() => toggleSpotVisited(spot).catch(console.error)}
                    />
                  </div>
                ))}
              </div>
            ) : (
              <div className="empty-state">暂无去过的景点</div>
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
                      onFavorite={() => toggleRouteFavorite(route).catch(console.error)}
                      onVisited={() => toggleRouteVisited(route).catch(console.error)}
                    />
                  </div>
                );
              })}
            </div>
          ) : (
            <div className="empty-state">暂无去过的路线</div>
          )}
        </div>

        <div className="card" style={{ padding: 16 }}>
          {selectedId ? (
            <>
              <button className="btn btn-primary" onClick={uploadMedia}>
                上传照片/视频
              </button>
              <div style={{ display: "grid", gap: 12, marginTop: 16 }}>
                {media.map((item) => (
                  <MediaPreview key={item.id} item={item} />
                ))}
              </div>
              <NotesPanel
                entityType={subTab === "spots" ? "spot" : "route"}
                entityId={selectedId}
              />
            </>
          ) : (
            <div className="empty-state">选择一条历史记录</div>
          )}
        </div>
      </div>
    </div>
  );
}

function MediaPreview({ item }: { item: MediaRecord }) {
  const [src, setSrc] = useState<string>("");

  useEffect(() => {
    api.getMediaAbsolutePath(item.file_path).then((abs) => {
      setSrc(convertFileSrc(abs));
    });
  }, [item.file_path]);

  if (!src) return null;
  if (item.media_type === "video") {
    return <video controls src={src} style={{ width: "100%", borderRadius: 12 }} />;
  }
  return <img src={src} alt="" style={{ width: "100%", borderRadius: 12 }} />;
}
