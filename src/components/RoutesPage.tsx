import { useState } from "react";
import { api, providerLabel } from "../api";
import type { NormalizedRoute } from "../types";
import { RouteCard } from "./RouteCard";
import { RouteDetailModal } from "./RouteDetailModal";

export function RoutesPage() {
  const [keyword, setKeyword] = useState("");
  const [routes, setRoutes] = useState<NormalizedRoute[]>([]);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [loading, setLoading] = useState(false);
  const [detailRoute, setDetailRoute] = useState<NormalizedRoute | null>(null);

  const search = async (forceRefresh = false) => {
    if (!keyword.trim()) return;
    setLoading(true);
    try {
      const result = await api.searchRoutes(keyword.trim(), forceRefresh);
      setRoutes(result.routes);
      setErrors(result.provider_errors);
    } finally {
      setLoading(false);
    }
  };

  return (
    <div>
      <div className="card" style={{ padding: 16, marginBottom: 16 }}>
        <div className="field" style={{ marginBottom: 0 }}>
          <label>搜索路线（Enter 搜索）</label>
          <div style={{ display: "flex", gap: 8 }}>
            <input
              value={keyword}
              onChange={(e) => setKeyword(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") search();
              }}
              placeholder="输入路线名称、山名、地点"
              style={{ flex: 1 }}
            />
            <button className="btn btn-primary" onClick={() => search()}>
              搜索
            </button>
            <button className="btn" onClick={() => search(true)}>
              强制刷新
            </button>
          </div>
        </div>
      </div>

      {Object.entries(errors).map(([k, v]) => (
        <div key={k} className="muted" style={{ marginBottom: 8 }}>
          {providerLabel(k)}：{v}
        </div>
      ))}

      {loading ? (
        <div className="empty-state">搜索中…</div>
      ) : (
        <div className="route-list">
          {routes.map((route) => (
            <RouteCard
              key={route.id}
              route={route}
              onFavorite={async () => {
                await api.toggleRouteFavorite(route);
                await search();
              }}
              onVisited={async () => {
                await api.toggleRouteVisited(route);
                await search();
              }}
              onOpenDetail={async () => {
                const detail = await api.getRouteDetail(route.provider, route.external_id);
                setDetailRoute(detail);
              }}
            />
          ))}
          {!routes.length && <div className="empty-state">输入关键词后按 Enter 搜索</div>}
        </div>
      )}

      {detailRoute && (
        <RouteDetailModal route={detailRoute} onClose={() => setDetailRoute(null)} />
      )}
    </div>
  );
}
