import { z } from "zod";

export const qaCandidateSchema = z
  .object({
    kind: z.string(),
    name: z.string().min(1),
    city: z.string().optional().default(""),
    search_keyword: z.string().optional(),
    searchKeyword: z.string().optional(),
    reason: z.string().optional().default(""),
  })
  .transform((candidate) => {
    const kind = candidate.kind.toLowerCase();
    return {
      kind: kind.includes("route") || kind.includes("线") || kind.includes("徒步") ? "route" : "spot",
      name: candidate.name,
      city: candidate.city,
      search_keyword: candidate.search_keyword || candidate.searchKeyword || candidate.name,
      reason: candidate.reason,
    } as const;
  });

export const qaLlmSchema = z.object({
  reply: z.string().min(1),
  off_topic: z.boolean().optional().default(false),
  candidates: z.array(qaCandidateSchema).optional().default([]),
});

export type QaLlmResult = z.infer<typeof qaLlmSchema>;

export function stripThinkTags(text: string): string {
  return text
    .replace(/<think>[\s\S]*?<\/think>/gi, "")
    .replace(/<\/?think>/gi, "")
    .trim();
}

export function extractJsonText(raw: string): string {
  const stripped = stripThinkTags(raw);
  const fenced = stripped.match(/```(?:json)?\s*([\s\S]*?)```/i);
  if (fenced?.[1]) {
    return fenced[1].trim();
  }
  const start = stripped.indexOf("{");
  const end = stripped.lastIndexOf("}");
  if (start >= 0 && end > start) {
    return stripped.slice(start, end + 1);
  }
  return stripped;
}

export function parseQaLlmContent(raw: string): QaLlmResult {
  const jsonText = extractJsonText(raw);
  const parsed: unknown = JSON.parse(jsonText);
  return qaLlmSchema.parse(parsed);
}
