export const CACHE_ONLY_HINT =
  "未填写高德 API Key，当前仅浏览已缓存的景点和路线，省份也只显示有缓存的。填写 Key 后可在线拉取并查看全部省市。";

export function hasAmapKey(key?: string | null) {
  return Boolean(key?.trim());
}

export function CacheOnlyHint({ compact = false }: { compact?: boolean }) {
  if (compact) {
    return <p className="field-hint">{CACHE_ONLY_HINT}</p>;
  }
  return <div className="card cache-only-banner">{CACHE_ONLY_HINT}</div>;
}
