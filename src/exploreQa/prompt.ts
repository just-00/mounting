import { ratingValue, scenicRank } from "../poiKind";
import type { PoiRecord } from "../types";

export { ratingValue, scenicRank };

export const QA_SYSTEM_PROMPT = `你是走山 App 的景点与徒步推荐助手。
只回答中国大陆的自然景点、公园、山峰、湖泊湿地，以及徒步/登山路线。
天气、装备导购、闲聊、编程等一律拒绝：设 off_topic=true，reply 里简短拉回主题，candidates 为空数组。

必须只输出一个 JSON 对象，不要 markdown，不要解释，不要 <think>。格式：
{"reply":"给用户看的中文说明","off_topic":false,"candidates":[{"kind":"spot或route","name":"名称","city":"城市名","search_keyword":"真实地名或山名","reason":"一句话理由"}]}

规则：
- candidates 按推荐优先级从前到后，3 到 6 条。
- kind=spot 表示自然景点，kind=route 表示徒步线。
- search_keyword 必须是真实地名/山名（如「西湖」「径山」），禁止编造线路标题当搜索词。
- 优先从「本地景点」名单里选 name，以提高命中。
- 不要重复已经在对话里「已推荐」过的条目。`;

export type ChatTurn = { role: "user" | "assistant"; content: string };

export function pickCatalogPois(
  pois: PoiRecord[],
  districtName: string,
  streetName: string,
  limit = 80,
): PoiRecord[] {
  const ranked = [...pois].sort((a, b) => {
    const streetA = streetName && (a.address.includes(streetName) || a.name.includes(streetName)) ? 1 : 0;
    const streetB = streetName && (b.address.includes(streetName) || b.name.includes(streetName)) ? 1 : 0;
    if (streetA !== streetB) return streetB - streetA;
    const districtA =
      districtName &&
      (a.district_name === districtName || a.address.includes(districtName) || a.name.includes(districtName))
        ? 1
        : 0;
    const districtB =
      districtName &&
      (b.district_name === districtName || b.address.includes(districtName) || b.name.includes(districtName))
        ? 1
        : 0;
    if (districtA !== districtB) return districtB - districtA;
    const scenic = scenicRank(b.scenic_level) - scenicRank(a.scenic_level);
    if (scenic) return scenic;
    const rating = ratingValue(b.rating) - ratingValue(a.rating);
    if (rating) return rating;
    const fav = Number(b.favorited) - Number(a.favorited);
    if (fav) return fav;
    return Number(b.visited) - Number(a.visited);
  });
  return ranked.slice(0, limit);
}

export function buildUserPrompt(input: {
  provinceName: string;
  cityName: string;
  districtName: string;
  streetName: string;
  selectedPoiName?: string;
  catalog: PoiRecord[];
  question: string;
}): string {
  const region = [input.provinceName, input.cityName, input.districtName, input.streetName]
    .filter(Boolean)
    .join(" ");
  const catalogLines = input.catalog
    .map((poi) => {
      const extra = [poi.scenic_level, poi.rating].filter((item) => item.trim()).join(" ");
      const flags = [poi.favorited ? "已收藏" : "", poi.visited ? "已去过" : ""].filter(Boolean).join(" ");
      return `- ${poi.name}${extra ? ` ${extra}` : ""}${flags ? `（${flags}）` : ""}`;
    })
    .join("\n");
  const looking = input.selectedPoiName ? `用户正在看：${input.selectedPoiName}\n` : "";
  return `当前区域：${region || "未知"}
${looking}本地景点（优先从中选，最多 80 个）：
${catalogLines || "（当前区域暂无缓存景点）"}

用户问题：${input.question}`;
}

export function compactAssistantHistory(reply: string, names: string[]): string {
  const list = names.filter(Boolean);
  if (!list.length) return reply;
  return `${reply}\n[已推荐: ${list.join(", ")}]`;
}

export function clipHistory(turns: ChatTurn[], maxMessages = 6): ChatTurn[] {
  if (turns.length <= maxMessages) return turns;
  return turns.slice(-maxMessages);
}
