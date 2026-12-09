import { useEffect, useMemo, useState } from "react";
import { api } from "../api";
import {
  collectRoutePhotos,
  getCachedRouteDetail,
  openOriginalSite,
  routeImageSrc,
  setCachedRouteDetail,
} from "../routeDetail";
import type { NormalizedRoute, RouteDetail, RouteDetailStat } from "../types";

interface Props {
  route: NormalizedRoute;
  onClose: () => void;
}

const PRIMARY_STAT_LABELS = ["总里程", "累计爬升", "最高海拔", "运动耗时", "轨迹编号"] as const;

function realTags(tags: string[]) {
  return tags
    .map((tag) => tag.replace(/^标签[:：]?\s*/u, "").trim())
    .filter((tag) => tag.length > 0 && tag !== "标签");
}

function realNote(value: string | null | undefined) {
  const text = value?.trim() ?? "";
  return text ? text : null;
}

function waypointCount(detail: RouteDetail | null) {
  const fromStats = detail?.stats.find((stat) => stat.label === "标注点")?.value;
  if (fromStats) return fromStats;
  const points = detail?.waypoints ?? [];
  if (!points.length) return null;
  const markers = points.filter((point) => point.kind === "point");
  return String(markers.length || points.length);
}

function splitStats(stats: RouteDetailStat[], detail: RouteDetail | null) {
  const primary = PRIMARY_STAT_LABELS.map((label) => stats.find((stat) => stat.label === label)).filter(
    (stat): stat is RouteDetailStat => Boolean(stat),
  );
  const secondary = stats.filter(
    (stat) => !PRIMARY_STAT_LABELS.includes(stat.label as (typeof PRIMARY_STAT_LABELS)[number]),
  );
  if (!secondary.some((stat) => stat.label === "标注点")) {
    const count = waypointCount(detail);
    if (count) secondary.push({ label: "标注点", value: count });
  }
  const author = secondary.filter((stat) => stat.label === "作者");
  const rest = secondary.filter((stat) => stat.label !== "作者");
  return { primary, secondary: [...rest, ...author] };
}

export function RouteDetailPopover({ route, onClose }: Props) {
  const cached = getCachedRouteDetail(route);
  const [detail, setDetail] = useState<RouteDetail | null>(cached);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  useEffect(() => {
    let cancelled = false;
    const existing = getCachedRouteDetail(route);
    if (existing) {
      setDetail(existing);
    }
    setError(null);
    api
      .getRouteDetail(route.provider, route.external_id, route.source_url)
      .then((next) => {
        if (cancelled) return;
        const merged = {
          ...next,
          route: {
            ...next.route,
            cover_url: route.cover_url || next.route.cover_url,
            track_preview_url: route.track_preview_url || next.route.track_preview_url,
          },
        };
        setCachedRouteDetail(route, merged);
        setDetail(merged);
      })
      .catch((err: unknown) => {
        if (cancelled) return;
        if (!getCachedRouteDetail(route)) {
          setError(err instanceof Error ? err.message : String(err));
        }
      });
    return () => {
      cancelled = true;
    };
  }, [route.external_id, route.provider, route.source_url]);

  const title = detail?.route.title || route.title;
  const { primary, secondary } = splitStats(detail?.stats ?? [], detail);
  const tags = realTags(detail?.tags ?? []);
  const note = realNote(detail?.description);
  const images = useMemo(() => collectRoutePhotos(route, detail), [route, detail]);

  return (
    <div
      className="route-detail-popover-backdrop"
      onClick={(event) => {
        event.stopPropagation();
        onClose();
      }}
      role="presentation"
    >
      <div
        className="route-detail-popover card"
        role="dialog"
        aria-modal="true"
        aria-label={`${title} 详情`}
        onClick={(event) => event.stopPropagation()}
      >
        <div className="route-detail-popover-header">
          <strong>{title}</strong>
          <button type="button" className="btn" onClick={onClose}>
            关闭
          </button>
        </div>

        {error ? <div className="muted">加载失败：{error}</div> : null}
        {!detail && !error ? <div className="muted">详情加载中…</div> : null}

        {detail ? (
          <>
            {images.length ? (
              <div className="route-detail-photos">
                {images.map((src) => (
                  <img
                    key={src}
                    className="route-detail-photo"
                    src={routeImageSrc(src) ?? src}
                    alt=""
                    decoding="async"
                    onError={(e) => {
                      (e.currentTarget as HTMLImageElement).style.display = "none";
                    }}
                  />
                ))}
              </div>
            ) : null}

            {primary.length ? (
              <div className="route-detail-stats route-detail-stats-primary">
                {primary.map((stat) => (
                  <div
                    key={stat.label}
                    className="route-detail-stat route-detail-stat-primary"
                    data-label={stat.label}
                  >
                    <strong>{stat.value}</strong>
                    <span>{stat.label}</span>
                  </div>
                ))}
              </div>
            ) : null}

            {secondary.length ? (
              <div className="route-detail-stats route-detail-stats-secondary">
                {secondary.map((stat) => (
                  <div key={stat.label} className="route-detail-stat" data-label={stat.label}>
                    <strong>{stat.value}</strong>
                    <span>{stat.label}</span>
                  </div>
                ))}
              </div>
            ) : null}

            {tags.length ? (
              <div className="route-detail-block route-detail-block-inline">
                <div className="route-detail-block-title">标签</div>
                <div className="route-detail-tags">
                  {tags.map((tag) => (
                    <span key={tag}>{tag}</span>
                  ))}
                </div>
              </div>
            ) : null}

            {note ? (
              <div className="route-detail-block">
                <div className="route-detail-block-title">备注</div>
                <p className="route-detail-description">{note}</p>
              </div>
            ) : null}

            {route.source_url ? (
              <div className="route-detail-source">
                <button
                  type="button"
                  className="btn"
                  onClick={() => {
                    openOriginalSite(route.source_url).catch(console.error);
                  }}
                >
                  原站链接
                </button>
                <div className="muted" style={{ fontSize: "0.82rem", marginTop: 8, wordBreak: "break-all" }}>
                  {route.source_url}
                </div>
              </div>
            ) : null}
          </>
        ) : null}
      </div>
    </div>
  );
}
