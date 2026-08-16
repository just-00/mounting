import { providerLabel } from "../api";
import type { NormalizedRoute } from "../types";

interface Props {
  route: NormalizedRoute;
  onFavorite: () => void;
  onVisited: () => void;
  onOpenDetail: () => void;
}

export function RouteCard({ route, onFavorite, onVisited, onOpenDetail }: Props) {
  return (
    <div className="route-card card">
      <img
        src={route.cover_url || route.track_preview_url || ""}
        alt={route.title}
        onError={(e) => {
          (e.target as HTMLImageElement).style.display = "none";
        }}
      />
      <div>
        <div style={{ display: "flex", gap: 8, alignItems: "center", marginBottom: 8 }}>
          <strong>{route.title}</strong>
          <span className="tag">{providerLabel(route.provider)}</span>
        </div>
        <div className="muted" style={{ fontSize: "0.9rem", marginBottom: 10 }}>
          {[
            route.distance != null ? `${route.distance} km` : null,
            route.elevation_gain != null ? `爬升 ${route.elevation_gain} m` : null,
            route.duration,
            route.difficulty,
          ]
            .filter(Boolean)
            .join(" · ")}
        </div>
        <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
          <button className="btn" onClick={onOpenDetail}>
            查看详情
          </button>
          <button className={`btn ${route.favorited ? "btn-primary" : ""}`} onClick={onFavorite}>
            {route.favorited ? "取消收藏" : "收藏"}
          </button>
          <button className="btn" onClick={onVisited}>
            {route.visited ? "取消去过" : "标记去过"}
          </button>
          <a className="btn" href={route.source_url} target="_blank" rel="noreferrer">
            原文
          </a>
        </div>
      </div>
    </div>
  );
}
