import type { PoiRecord } from "./types";

export type SpotKind =
  | "scenic"
  | "park"
  | "forest"
  | "reserve"
  | "geo"
  | "mountain"
  | "wetland"
  | "lake"
  | "other";

export const SPOT_KIND_OPTIONS: { id: SpotKind; label: string; color: string }[] = [
  { id: "scenic", label: "风景名胜", color: "#bc6c25" },
  { id: "park", label: "公园", color: "#2d6a4f" },
  { id: "forest", label: "森林公园", color: "#1b4332" },
  { id: "reserve", label: "自然保护区", color: "#40916c" },
  { id: "geo", label: "地质公园", color: "#9c6644" },
  { id: "mountain", label: "山峰", color: "#6d597a" },
  { id: "wetland", label: "湿地", color: "#2a9d8f" },
  { id: "lake", label: "湖泊", color: "#1d6fa3" },
  { id: "other", label: "其他", color: "#7a847c" },
];

const SPOT_KIND_BY_ID = Object.fromEntries(
  SPOT_KIND_OPTIONS.map((option) => [option.id, option]),
) as Record<SpotKind, (typeof SPOT_KIND_OPTIONS)[number]>;

export function getSpotKindOption(kind: SpotKind) {
  return SPOT_KIND_BY_ID[kind];
}

const SUB_POI_SEPARATORS = /[-—－–]/;

export function isSecondaryPoiName(name: string) {
  const match = name.match(SUB_POI_SEPARATORS);
  if (!match || match.index == null || match.index === 0) return false;
  const parent = name.slice(0, match.index).trim();
  const child = name.slice(match.index + match[0].length).trim();
  return [...parent].length >= 2 && child.length > 0;
}

export function classifyPoi(poi: Pick<PoiRecord, "name" | "types">): SpotKind {
  const name = poi.name;
  const types = poi.types;
  const blob = `${name};${types}`;

  if (blob.includes("森林公园")) return "forest";
  if (blob.includes("地质公园")) return "geo";
  if (name.includes("自然保护区") || name.includes("保护区") || types.includes("自然保护区")) {
    return "reserve";
  }
  if (blob.includes("湿地")) return "wetland";
  if (blob.includes("湖泊") || name.includes("水库") || types.includes("湖泊") || /湖$/.test(name)) {
    return "lake";
  }
  if (
    blob.includes("植物园") ||
    types.includes("公园广场;公园") ||
    (name.includes("公园") && !name.includes("森林公园") && !name.includes("地质公园"))
  ) {
    return "park";
  }
  if (
    (types.includes("自然地名") && types.includes("山")) ||
    blob.includes("山峰") ||
    /[峰岭岳]$/.test(name)
  ) {
    return "mountain";
  }
  if (
    types.includes("风景名胜") ||
    types.includes("旅游景点") ||
    types.includes("世界遗产") ||
    types.includes("观景点") ||
    name.includes("风景区") ||
    name.includes("景区") ||
    name.includes("名胜")
  ) {
    return "scenic";
  }
  if (name.includes("山")) return "mountain";
  return "other";
}
