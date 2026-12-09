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

const DENIED_TYPE_MARKERS = [
  "交通设施",
  "停车场",
  "道路附属",
  "公司企业",
  "科教文化",
  "汽车服务",
  "热点地名",
  "商务住宅",
  "住宿服务",
  "餐饮服务",
  "购物服务",
];

const DENIED_NAME_MARKERS = [
  "服务区",
  "停车场",
  "培训",
  "驾校",
  "物流",
  "速运",
  "快递",
  "分拨",
  "仓库",
  "村民委员会",
  "村委会",
  "居民委员会",
  "居委会",
  "街道办事处",
  "人民政府",
  "镇政府",
  "乡政府",
  "派出所",
  "党群服务",
  "便民服务中心",
  "社区服务中心",
  "政务服务",
  "政府机构",
  "政府机关",
  "住宅区",
  "住宅小区",
  "小区",
  "公寓",
  "别墅",
  "住宅",
  "家园",
  "新村",
  "楼盘",
  "商品房",
  "有限公司",
  "公司",
  "酒店",
  "宾馆",
  "饭店",
  "广告",
  "石油",
  "燃气",
  "加油站",
  "餐饮",
  "美食",
  "大闸蟹",
  "特产",
];

const ALLOWED_TYPE_MARKERS = [
  "公园广场",
  "植物园",
  "城市广场",
  "风景名胜",
  "旅游景点",
  "世界遗产",
  "海滩",
  "观景点",
  "湖泊",
  "湿地",
  "自然保护区",
  "地质公园",
  "山峰",
  "风景区",
  "公园",
];

const ALLOWED_NAME_MARKERS = [
  "森林公园",
  "植物园",
  "风景区",
  "湿地",
  "名胜",
  "景区",
  "古镇",
  "公园",
];

const RESIDENTIAL_NAME_SUFFIXES = ["花园", "名苑", "华庭", "嘉园", "佳园"];
const SCENIC_NAME_KEEP = ["公园", "风景", "景区", "名胜", "植物", "园林"];

function isResidentialCompoundName(name: string) {
  if (SCENIC_NAME_KEEP.some((marker) => name.includes(marker))) return false;
  return RESIDENTIAL_NAME_SUFFIXES.some((suffix) => name.endsWith(suffix));
}

function hasMarker(text: string, markers: readonly string[]) {
  return markers.some((marker) => text.includes(marker));
}

export function isNonNaturePoi(poi: Pick<PoiRecord, "name" | "types">) {
  const { name, types } = poi;
  if (hasMarker(types, DENIED_TYPE_MARKERS)) return true;
  if (hasMarker(name, DENIED_NAME_MARKERS) || hasMarker(types, DENIED_NAME_MARKERS)) return true;
  if (isResidentialCompoundName(name)) return true;
  if (hasMarker(types, ALLOWED_TYPE_MARKERS) || hasMarker(name, ALLOWED_NAME_MARKERS)) return false;
  return true;
}

export function validPois(pois: PoiRecord[]) {
  return pois.filter(
    (poi) => (poi.latitude !== 0 || poi.longitude !== 0) && !isNonNaturePoi(poi),
  );
}

export function scenicRank(level: string): number {
  if (level.includes("5A")) return 5;
  if (level.includes("4A")) return 4;
  if (level.includes("3A")) return 3;
  if (level.includes("2A")) return 2;
  return 0;
}

export function ratingValue(rating: string): number {
  const n = Number.parseFloat(rating.trim());
  return Number.isFinite(n) ? n : 0;
}

export function comparePoiPopularity(a: PoiRecord, b: PoiRecord): number {
  const scenic = scenicRank(b.scenic_level) - scenicRank(a.scenic_level);
  if (scenic) return scenic;
  const rating = ratingValue(b.rating) - ratingValue(a.rating);
  if (rating) return rating;
  const cover = Number(Boolean(b.cover_url.trim())) - Number(Boolean(a.cover_url.trim()));
  if (cover) return cover;
  const fav = Number(b.favorited) - Number(a.favorited);
  if (fav) return fav;
  return a.name.localeCompare(b.name, "zh");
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
    types.includes("城市广场") ||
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
