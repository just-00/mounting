import { useState } from "react";
import { routeImageSrc } from "../routeDetail";
import type { NormalizedRoute } from "../types";
import { RouteDetailPopover } from "./RouteDetailPopover";

interface Props {
  route: NormalizedRoute;
  onFavorite: () => void;
  onVisited: () => void;
}

function metaBits(route: NormalizedRoute) {
  return [
    route.distance != null ? `${route.distance} km` : null,
    route.duration,
    route.difficulty,
    route.location,
  ].filter(Boolean);
}

function dateBits(route: NormalizedRoute) {
  return [validPublishedAt(route.published_at)].filter(Boolean);
}

function validPublishedAt(value: string | null | undefined) {
  if (!value) return null;
  if (value.startsWith("1970-01-01")) return null;
  return value;
}

function statBits(route: NormalizedRoute) {
  return [
    route.popularity != null ? `下载 ${route.popularity}` : null,
    route.likes != null ? `赞 ${route.likes}` : null,
    route.collections != null ? `收藏 ${route.collections}` : null,
  ].filter(Boolean);
}

export function RouteCard({ route, onFavorite, onVisited }: Props) {
  const [detailOpen, setDetailOpen] = useState(false);
  const imageUrl = routeImageSrc(route.cover_url || route.track_preview_url);
  const meta = metaBits(route);
  const date = dateBits(route);
  const stats = statBits(route);

  return (
    <div className="route-card card">
      {imageUrl ? (
        <img
          src={imageUrl}
          alt={route.title}
          decoding="async"
          onError={(e) => {
            (e.target as HTMLImageElement).style.display = "none";
          }}
        />
      ) : (
        <div className="route-card-placeholder">暂无封面</div>
      )}
      <div>
        <strong style={{ display: "block", marginBottom: 6 }}>{route.title}</strong>
        {meta.length ? (
          <div className="muted" style={{ fontSize: "0.9rem", marginBottom: 4 }}>
            {meta.join(" · ")}
          </div>
        ) : null}
        {date.length ? (
          <div className="muted" style={{ fontSize: "0.85rem", marginBottom: 4 }}>
            {date.join(" · ")}
          </div>
        ) : null}
        {stats.length ? (
          <div className="muted" style={{ fontSize: "0.85rem", marginBottom: 10 }}>
            {stats.join(" · ")}
          </div>
        ) : (
          <div style={{ marginBottom: 10 }} />
        )}
        <div className="route-card-actions">
          <button
            type="button"
            className="btn"
            disabled={!route.source_url}
            onClick={(e) => {
              e.stopPropagation();
              setDetailOpen(true);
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
            className={`btn ${route.visited ? "btn-primary" : ""}`}
            onClick={(e) => {
              e.stopPropagation();
              onVisited();
            }}
          >
            {route.visited ? "取消去过" : "标记去过"}
          </button>
        </div>
      </div>
      {detailOpen ? (
        <RouteDetailPopover route={route} onClose={() => setDetailOpen(false)} />
      ) : null}
    </div>
  );
}
