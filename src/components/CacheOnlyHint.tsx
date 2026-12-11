import type { AmapStatus, LlmStatus } from "../types";

export const CACHE_ONLY_HINT =
  "未填写高德 API Key，当前仅浏览已缓存的省市和景点。填写 Key 后可在线拉取全部省市。两步路路线搜索不需要这个 Key。";

export const AMAP_CHECKING_HINT = "正在检测高德连通…";

export const LLM_CHECKING_HINT = "正在检测问答接口…";

export function hasAmapKey(key?: string | null) {
  return Boolean(key?.trim());
}

export function emptyAmapStatus(): AmapStatus {
  return { reachable: false, reason: "未填写高德 API Key" };
}

export function cacheOnlyHintText(status?: AmapStatus | null) {
  const reason = status?.reason?.trim() || "";
  if (!reason || reason.includes("未填写")) return CACHE_ONLY_HINT;
  if (reason.includes("正在检测")) return AMAP_CHECKING_HINT;
  if (reason.includes("超额")) {
    return "高德今日已超额，当前只能浏览已缓存的省市和景点。两步路路线仍可在线搜索。";
  }
  return `高德 API 无法连通（${reason}），当前只能浏览已缓存的省市和景点。两步路路线仍可在线搜索。`;
}

export function qaCacheOnlyHint(status?: AmapStatus | null) {
  const reason = status?.reason?.trim() || "";
  if (reason.includes("正在检测")) return AMAP_CHECKING_HINT;
  if (reason.includes("超额")) {
    return "高德今日已超额，问答景点只能匹配已缓存数据；两步路路线仍可在线搜索。";
  }
  return "高德无法在线检索景点，问答景点只能匹配已缓存数据；两步路路线仍可在线搜索。";
}

export function emptyLlmStatus(): LlmStatus {
  return { reachable: false, reason: LLM_CHECKING_HINT };
}

export function CacheOnlyHint({
  compact = false,
  status,
  text,
  danger = false,
}: {
  compact?: boolean;
  status?: AmapStatus | null;
  text?: string;
  danger?: boolean;
}) {
  const message = text ?? cacheOnlyHintText(status);
  const quota =
    message.includes("超额") ||
    message.includes("余额") ||
    Boolean(status?.reason?.includes("超额"));
  const tone = danger || quota ? " is-danger" : "";
  if (compact) {
    return <p className={`field-hint${tone}`}>{message}</p>;
  }
  return <div className={`card cache-only-banner${tone}`}>{message}</div>;
}
