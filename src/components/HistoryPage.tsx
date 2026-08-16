import { useEffect, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { api } from "../api";
import type { MediaRecord, RouteRecord, SpotRecord } from "../types";
import { NotesPanel } from "./NotesPanel";

type SubTab = "spots" | "routes";

export function HistoryPage() {
  const [subTab, setSubTab] = useState<SubTab>("spots");
  const [spots, setSpots] = useState<SpotRecord[]>([]);
  const [routes, setRoutes] = useState<RouteRecord[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [media, setMedia] = useState<MediaRecord[]>([]);

  const load = async () => {
    setSpots(await api.getSpotRecords("history"));
    setRoutes(await api.getRouteRecords("history"));
  };

  useEffect(() => {
    load().catch(console.error);
  }, []);

  useEffect(() => {
    if (!selectedId) return;
    const entityType = subTab === "spots" ? "spot" : "route";
    api.getMedia(entityType, selectedId).then(setMedia).catch(console.error);
  }, [selectedId, subTab]);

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
                    padding: "12px 0",
                    borderBottom: "1px solid var(--color-border)",
                    cursor: "pointer",
                  }}
                  onClick={() => setSelectedId(spot.id)}
                >
                  <strong>{spot.name}</strong>
                  <div className="muted">
                    {spot.province_name} · {spot.city_name}
                  </div>
                </div>
              ))
            : routes.map((route) => (
                <div
                  key={route.id}
                  style={{
                    padding: "12px 0",
                    borderBottom: "1px solid var(--color-border)",
                    cursor: "pointer",
                  }}
                  onClick={() => setSelectedId(route.id)}
                >
                  <strong>{route.title}</strong>
                </div>
              ))}
          {!spots.length && subTab === "spots" && (
            <div className="empty-state">暂无去过的景点</div>
          )}
          {!routes.length && subTab === "routes" && (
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
