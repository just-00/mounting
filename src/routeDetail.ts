import { openExternalUrl } from "./openExternal";
import type { NormalizedRoute, RouteRecord } from "./types";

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

export function openRouteDetail(route: NormalizedRoute) {
  return openExternalUrl(route.source_url).catch(console.error);
}
