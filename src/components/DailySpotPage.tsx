import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "../api";
import type { DailySpotResponse } from "../types";

export function DailySpotPage() {
  const [data, setData] = useState<DailySpotResponse | null>(null);
  const [prefetchError, setPrefetchError] = useState<string | null>(null);
  const [waitingSince, setWaitingSince] = useState<number | null>(null);

  const load = useCallback(async () => {
    const result = await api.getDailySpot();
    setData(result);
    if (result.status === "ready" && result.poi) {
      setWaitingSince(null);
      setPrefetchError(null);
    }
  }, []);

  useEffect(() => {
    let cancelled = false;

    const bootstrap = async () => {
      await load();
      if (cancelled) return;
      try {
        await api.ensurePoiPrefetch();
      } catch (err) {
        console.error(err);
      }
    };

    bootstrap().catch(console.error);

    const unsubs: Array<() => void> = [];
    listen<{ cityCode?: string; count?: number; total?: number }>("poi-prefetch-progress", (event) => {
      console.info("[poi] progress", event.payload);
      load().catch(console.error);
    }).then((u) => unsubs.push(u));
    listen("poi-prefetch-done", () => {
      console.info("[poi] done");
      load().catch(console.error);
    }).then((u) => unsubs.push(u));
    listen<string>("poi-prefetch-error", (event) => {
      console.error("[poi] error", event.payload);
      setPrefetchError(event.payload);
      load().catch(console.error);
    }).then((u) => unsubs.push(u));

    return () => {
      cancelled = true;
      unsubs.forEach((u) => u());
    };
  }, [load]);

  useEffect(() => {
    if (!data || (data.status === "ready" && data.poi)) {
      return;
    }
    if (waitingSince === null) {
      setWaitingSince(Date.now());
    }

    const timer = window.setInterval(() => {
      load().catch(console.error);
    }, 2000);

    return () => window.clearInterval(timer);
  }, [data, load, waitingSince]);

  if (!data) {
    return <div className="empty-state">加载中…</div>;
  }

  if (data.status !== "ready" || !data.poi) {
    const waitedSec =
      waitingSince === null ? 0 : Math.max(0, Math.floor((Date.now() - waitingSince) / 1000));

    return (
      <div className="daily-page empty-state">
        <h2>{data.message || "正在加载景点数据…"}</h2>
        <p className="muted">正在拉取推荐区域的景点，拿到第一个就会展示</p>
        {waitedSec > 0 && <p className="muted">已等待 {waitedSec} 秒</p>}
        {prefetchError && (
          <p style={{ color: "#b00020", marginTop: 12 }}>
            拉取失败：{prefetchError}
            <br />
            请检查设置中的高德 API Key 是否正确。
          </p>
        )}
      </div>
    );
  }

  const poi = data.poi;
  const image = poi.cover_url || "https://picsum.photos/seed/mounting/1200/800";

  return (
    <div className="daily-page">
      <img className="daily-image card" src={image} alt={poi.name} />
      <h1 className="daily-title">{poi.name}</h1>
      <p className="muted">
        {poi.province_name} · {poi.city_name}
      </p>
    </div>
  );
}
