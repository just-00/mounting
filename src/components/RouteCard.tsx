import type { NormalizedRoute } from "../types";
import { openExternalUrl } from "../openExternal";
interface Props {
  route: NormalizedRoute;
  onFavorite: () => void;
  onVisited: () => void;
  onOpenDetail: () => void;
}

export function RouteCard({ route, onFavorite, onVisited, onOpenDetail }: Props) {
  const imageUrl = route.cover_url || route.track_preview_url;

  return (
    <div className="route-card card">
      {imageUrl ? (
        <img
          src={imageUrl}
          alt={route.title}
          onError={(e) => {
            (e.target as HTMLImageElement).style.display = "none";
          }}
        />
      ) : (
        <div
          className="route-card-placeholder"
          style={{
            width: 120,
            minHeight: 80,
            background: "#f0ebe3",
            borderRadius: 8,
            display: "flex",
            alignItems: "center",
            justifyContent: "center",
            color: "#8a8178",
            fontSize: "0.85rem",
          }}
        >
          暂无封面
        </div>
      )}
      <div>
        <strong style={{ display: "block", marginBottom: 8 }}>{route.title}</strong>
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
        <div className="route-card-actions">
          <button
            className="btn"
            onClick={(e) => {
              e.stopPropagation();
              onOpenDetail();
            }}
          >
            详情
          </button>
          <button
            className={`btn ${route.favorited ? "btn-primary" : ""}`}
            onClick={(e) => {
              e.stopPropagation();
              onFavorite();
            }}
          >
            {route.favorited ? "取消收藏" : "收藏"}
          </button>
          <button
            className="btn"
            onClick={(e) => {
              e.stopPropagation();
              onVisited();
            }}
          >
            {route.visited ? "取消去过" : "标记去过"}
          </button>
          <button
            type="button"
            className="btn"
            onClick={(e) => {
              e.stopPropagation();
              openExternalUrl(route.source_url).catch(console.error);
            }}
          >
            原文
          </button>
        </div>
      </div>
    </div>
  );
}
