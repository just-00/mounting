import { describe, expect, it } from "vitest";
import { extractJsonText, parseQaLlmContent, stripThinkTags } from "./parse";

describe("parseQaLlmContent", () => {
  it("strips think tags and fenced json", () => {
    const raw = `<think>secret</think>
\`\`\`json
{"reply":"去西湖走走","off_topic":false,"candidates":[{"kind":"spot","name":"西湖","city":"杭州市","search_keyword":"西湖","reason":"轻松"}]}
\`\`\``;
    const result = parseQaLlmContent(raw);
    expect(result.reply).toBe("去西湖走走");
    expect(result.candidates[0]?.name).toBe("西湖");
    expect(stripThinkTags(raw)).not.toContain("secret");
  });

  it("parses raw object without fences", () => {
    const result = parseQaLlmContent('前言{"reply":"径山","candidates":[{"kind":"route","name":"径山","search_keyword":"径山"}]}后记');
    expect(result.reply).toBe("径山");
    expect(result.candidates[0]?.kind).toBe("route");
    expect(extractJsonText("not json")).toBe("not json");
  });
});
