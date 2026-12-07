import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "../api";
import type { DailySpotResponse } from "../types";

export function DailySpotPage() {
  const [data, setData] = useState<DailySpotResponse | null>(null);
  const [prefetchError, setPrefetchError] = useState<string | null>(null);

  const load = useCallback(async () => {
    const result = await api.getDailySpot();
    setData(result);
    if (result.status === "ready" && result.poi) {
      setPrefetchError(null);
      return;
    }
    if (result.status === "error" && result.message) {
      setPrefetchError(result.message);
    }
  }, []);

  const retry = async () => {
    setPrefetchError(null);
    try {
      await api.startPoiPrefetch();
      await load();
    } catch (err) {
      setPrefetchError(String(err));
    }
  };

  useEffect(() => {
    let cancelled = false;

    const bootstrap = async () => {
      try {
        await api.ensurePoiPrefetch();
      } catch (err) {
        if (!cancelled) setPrefetchError(String(err));
      }
      if (cancelled) return;
      await load();
    };

    bootstrap().catch((err) => {
      if (!cancelled) setPrefetchError(String(err));
    });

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

  const waiting =
    !!data &&
    data.status !== "error" &&
    data.status !== "no_region" &&
    !(data.status === "ready" && data.poi) &&
    !prefetchError;

  useEffect(() => {
    if (!waiting) {
      return;
    }

    const timer = window.setInterval(() => {
      load().catch(console.error);
    }, 2000);

    return () => window.clearInterval(timer);
  }, [load, waiting]);

  if (!data) {
    return <div className="empty-state">加载中…</div>;
  }

  if (data.status === "no_region") {
    return (
      <div className="daily-page empty-state">
        <h2>{data.message || "请先在设置中选择推荐区域"}</h2>
      </div>
    );
  }

  const failure = prefetchError || (data.status === "error" ? data.message : null);
  if (failure) {
    return (
      <div className="daily-page empty-state">
        <h2>景点数据加载失败</h2>
        <p className="daily-error">{failure}</p>
        <button className="btn" onClick={retry} style={{ marginTop: 12 }}>
          重试
        </button>
      </div>
    );
  }

  if (data.status !== "ready" || !data.poi) {
    return (
      <div className="daily-page empty-state">
        <h2>{data.message || "正在加载景点数据…"}</h2>
        <p className="muted">正在拉取推荐区域的景点，拿到第一个就会展示</p>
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
