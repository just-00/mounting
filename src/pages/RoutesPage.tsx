import { useState } from "react";
import { api, providerLabel } from "../api";
import { CacheOnlyHint, hasAmapKey } from "../components/CacheOnlyHint";
import { RouteCard } from "../components/RouteCard";
import { ROUTE_SORT_OPTIONS, type RouteSortType } from "../routeSort";
import type { NormalizedRoute } from "../types";

interface Props {
  amapKey?: string;
}

export function RoutesPage({ amapKey = "" }: Props) {
  const cacheOnly = !hasAmapKey(amapKey);
  const [keyword, setKeyword] = useState("");
  const [routes, setRoutes] = useState<NormalizedRoute[]>([]);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [loading, setLoading] = useState(false);
  const [routeSort, setRouteSort] = useState<RouteSortType>("0");
  const [searched, setSearched] = useState(false);

  const search = async (forceRefresh = false, sortType: RouteSortType = routeSort) => {
    if (!keyword.trim()) return;
    setLoading(true);
    try {
      const result = await api.searchRoutes(
        keyword.trim(),
        cacheOnly ? false : forceRefresh,
        undefined,
        sortType,
      );
      setRoutes(result.routes);
      setErrors(result.provider_errors);
      setSearched(true);
    } finally {
      setLoading(false);
    }
  };

  return (
    <div className="routes-page">
      {cacheOnly ? <CacheOnlyHint /> : null}
      <div className="card routes-search" style={{ padding: 16, marginBottom: 16 }}>
        <div className="field" style={{ marginBottom: 0 }}>
          <label>搜索路线（Enter 搜索）</label>
          <div style={{ display: "flex", gap: 8 }}>
            <input
              value={keyword}
              onChange={(e) => setKeyword(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  search();
                }
              }}
              placeholder="输入路线名称、山名、地点"
              style={{ flex: 1 }}
            />
            <select
              aria-label="路线排序"
              value={routeSort}
              onChange={(e) => {
                const next = e.target.value as RouteSortType;
                setRouteSort(next);
                if (keyword.trim()) {
                  void search(false, next);
                }
              }}
            >
              {ROUTE_SORT_OPTIONS.map((option) => (
                <option key={option.value} value={option.value}>
                  {option.label}
                </option>
              ))}
            </select>
            <button className="btn btn-primary" onClick={() => search()}>
              搜索
            </button>
            {!cacheOnly ? (
              <button className="btn" onClick={() => search(true)}>
                强制刷新
              </button>
            ) : null}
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
            />
          ))}
          {!routes.length && (
            <div className="empty-state">
              {searched
                ? cacheOnly
                  ? "没有该关键词的缓存路线"
                  : "没有匹配的路线"
                : "输入关键词后按 Enter 搜索"}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
