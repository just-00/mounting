import { convertFileSrc } from "@tauri-apps/api/core";
import { openExternalUrl } from "./openExternal";
import type { NormalizedRoute, PoiRecord, RouteDetail, RouteRecord, SpotRecord } from "./types";

const routeDetailCache = new Map<string, RouteDetail>();

function detailCacheKey(provider: string, externalId: string) {
  return `${provider}:${externalId}`;
}

export function spotToPoi(spot: SpotRecord): PoiRecord {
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
    parent_id: "",
    scenic_level: "",
    rating: "",
    open_time: "",
    tel: "",
    website: "",
    district_code: "",
    district_name: "",
    favorited: spot.favorited,
    visited: spot.visited,
    spot_id: spot.id,
  };
}

export function toNormalizedRoute(route: RouteRecord): NormalizedRoute {
  return {
    id: `${route.provider}:${route.external_id}`,
    provider: route.provider,
    external_id: route.external_id,
    title: route.title,
    distance: route.distance,
    elevation_gain: route.elevation_gain,
    duration: route.duration,
    difficulty: route.difficulty,
    cover_url: route.cover_url,
    track_preview_url: route.track_preview_url,
    source_url: route.source_url,
    popularity: route.popularity,
    location: route.location,
    author: route.author,
    published_at: route.published_at,
    likes: route.likes,
    collections: route.collections,
    favorited: route.favorited,
    visited: route.visited,
    route_id: route.id,
  };
}

export function getCachedRouteDetail(route: NormalizedRoute) {
  return routeDetailCache.get(detailCacheKey(route.provider, route.external_id)) ?? null;
}

export function setCachedRouteDetail(route: NormalizedRoute, detail: RouteDetail) {
  routeDetailCache.set(detailCacheKey(route.provider, route.external_id), detail);
}

export function routeImageSrc(url: string | null | undefined): string | null {
  const next = url?.trim();
  if (!next) return null;
  if (/^(https?:|data:|blob:|asset:)/i.test(next)) return next;
  try {
    return convertFileSrc(next);
  } catch {
    return next;
  }
}

function isLocalFilePath(url: string) {
  return (
    /^[a-zA-Z]:[\\/]/.test(url) ||
    url.startsWith("\\\\") ||
    (url.startsWith("/") && !url.startsWith("//"))
  );
}

function usablePhotoUrl(url: string | null | undefined) {
  const next = url?.trim();
  if (!next || next.startsWith("data:")) return null;
  if (isLocalFilePath(next)) return next;
  if (!/^https?:\/\//i.test(next)) return null;
  if (
    /\/images\/track\//i.test(next) ||
    /visit_photo|qrCode|defaultTrack|screen\.png|narrow\.png/i.test(next)
  ) {
    return null;
  }
  return next;
}

export function collectRoutePhotos(route: NormalizedRoute, detail: RouteDetail | null) {
  // 两步路列表里 img.guiji_pic 存在 cover_url，实际就是轨迹图。
  const urls = [
    route.cover_url,
    route.track_preview_url,
    ...(detail?.photos ?? []),
    ...(detail?.waypoints ?? []).map((point) => point.photo_url),
  ];
  const seen = new Set<string>();
  const photos: string[] = [];
  for (const url of urls) {
    const next = usablePhotoUrl(url);
    if (!next) continue;
    const key = next.replace(/%0A/gi, "").replace(/\n/g, "");
    if (seen.has(key)) continue;
    seen.add(key);
    photos.push(next);
  }
  return photos;
}

export function openOriginalSite(url: string) {
  return openExternalUrl(url);
}

