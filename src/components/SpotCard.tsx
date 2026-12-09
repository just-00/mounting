import type { SpotRecord } from "../types";

interface Props {
  spot: SpotRecord;
  onFavorite: () => void;
  onVisited: () => void;
}

export function SpotCard({ spot, onFavorite, onVisited }: Props) {
  return (
    <div className="route-card card">
      {spot.cover_url ? (
        <img
          src={spot.cover_url}
          alt={spot.name}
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
        <strong>{spot.name}</strong>
        <div className="muted" style={{ fontSize: "0.9rem", marginTop: 4, marginBottom: 10 }}>
          {spot.province_name} · {spot.city_name}
        </div>
        <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
          <button className={`btn ${spot.favorited ? "btn-primary" : ""}`} onClick={onFavorite}>
            {spot.favorited ? "取消收藏" : "收藏"}
          </button>
          <button className={`btn ${spot.visited ? "btn-primary" : ""}`} onClick={onVisited}>
            {spot.visited ? "取消去过" : "标记去过"}
          </button>
        </div>
      </div>
    </div>
  );
}
