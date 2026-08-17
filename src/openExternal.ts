import { openUrl } from "@tauri-apps/plugin-opener";

export async function openExternalUrl(url: string) {
  if (!url) return;
  try {
    await openUrl(url);
  } catch {
    window.open(url, "_blank", "noopener,noreferrer");
  }
}
