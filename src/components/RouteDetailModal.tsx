import { providerLabel } from "../api";
import type { NormalizedRoute } from "../types";

interface Props {
  route: NormalizedRoute;
  onClose: () => void;
}

export function RouteDetailModal({ route, onClose }: Props) {
  const preview = route.track_preview_url || route.cover_url;

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal card" onClick={(e) => e.stopPropagation()}>
        <div style={{ display: "flex", justifyContent: "space-between", gap: 12 }}>
          <div>
            <h2 style={{ marginTop: 0 }}>{route.title}</h2>
            <div className="muted">
              {providerLabel(route.provider)} ·{" "}
              {[
                route.distance != null ? `${route.distance} km` : null,
                route.elevation_gain != null ? `爬升 ${route.elevation_gain} m` : null,
                route.duration,
                route.difficulty,
              ]
                .filter(Boolean)
                .join(" · ")}
            </div>
          </div>
          <button className="btn" onClick={onClose}>
            关闭
          </button>
        </div>
        {preview ? (
          <img className="detail-preview" src={preview} alt="轨迹预览" style={{ marginTop: 16 }} />
        ) : (
          <div className="empty-state">暂无轨迹预览图</div>
        )}
        <div style={{ marginTop: 16 }}>
          <a href={route.source_url} target="_blank" rel="noreferrer">
            查看原站页面
          </a>
        </div>
      </div>
    </div>
  );
}
