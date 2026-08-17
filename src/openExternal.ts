import { openUrl } from "@tauri-apps/plugin-opener";

function normalizeExternalUrl(url: string): string | null {
  const trimmed = url.trim();
  if (!trimmed) return null;
  if (trimmed.startsWith("//")) return `https:${trimmed}`;
  if (/^https?:\/\//i.test(trimmed)) return trimmed;
  if (trimmed.startsWith("/")) return `https://www.2bulu.com${trimmed}`;
  return `https://${trimmed}`;
}

export async function openExternalUrl(url: string) {
  const next = normalizeExternalUrl(url);
  if (!next) {
    throw new Error("缺少原站链接");
  }
  await openUrl(next);
}
