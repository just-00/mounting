import { api } from "./api";
import type { NormalizedRoute } from "./types";

export function openRouteDetail(
  route: NormalizedRoute,
  setDetailRoute: (route: NormalizedRoute | null) => void,
) {
  setDetailRoute(route);
  api
    .getRouteDetail(route.provider, route.external_id)
    .then(setDetailRoute)
    .catch(console.error);
}
