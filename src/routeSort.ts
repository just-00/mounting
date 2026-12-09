export const ROUTE_SORT_OPTIONS = [
  { value: "0", label: "综合排名" },
  { value: "2", label: "轨迹时间" },
] as const;

export type RouteSortType = (typeof ROUTE_SORT_OPTIONS)[number]["value"];
