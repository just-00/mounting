import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "../api";
import type { DailySpotResponse, PoiRecord } from "../types";

function placeLabel(province: string, city: string, district: string) {
  const parts: string[] = [];
  for (const part of [province, city, district]) {
    const name = part.trim();
    if (!name || parts[parts.length - 1] === name) continue;
    parts.push(name);
  }
  return parts.join(" · ");
}

interface Props {
  amapKey?: string;
  onOpenExplore?: (poi: PoiRecord, mode?: "poi" | "place") => void;
}

export function DailySpotPage({ amapKey = "", onOpenExplore }: Props) {
  const cacheOnly = !amapKey.trim();
  const [data, setData] = useState<DailySpotResponse | null>(null);
  const [prefetchError, setPrefetchError] = useState<string | null>(null);
  const [waitingSince, setWaitingSince] = useState<number | null>(null);
  const [resolvedDistrict, setResolvedDistrict] = useState({ code: "", name: "" });

  const load = useCallback(async () => {
    const result = await api.getDailySpot();
    setData(result);
    if (result.status === "ready" && result.poi) {
      setWaitingSince(null);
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
      if (!cacheOnly) {
        await api.startPoiPrefetch();
      }
      await load();
    } catch (err) {
      setPrefetchError(String(err));
    }
  };

  useEffect(() => {
    let cancelled = false;

    const bootstrap = async () => {
      const result = await api.getDailySpot();
      if (cancelled) return;
      setData(result);
      if (result.status === "ready" && result.poi) {
        setWaitingSince(null);
        setPrefetchError(null);
        return;
      }
      if (result.status === "error" && result.message) {
        setPrefetchError(result.message);
      }
      if (!cacheOnly) {
        try {
          await api.ensurePoiPrefetch();
        } catch (err) {
          if (!cancelled) setPrefetchError(String(err));
        }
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
  }, [cacheOnly, load]);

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
    if (waitingSince === null) {
      setWaitingSince(Date.now());
    }

    const timer = window.setInterval(() => {
      load().catch(console.error);
    }, 2000);

    return () => window.clearInterval(timer);
  }, [load, waiting, waitingSince]);

  const poiId = data?.status === "ready" ? data.poi?.poi_id : null;
  const storedDistrictName = data?.poi?.district_name ?? "";
  const storedDistrictCode = data?.poi?.district_code ?? "";
  const poiLng = data?.poi?.longitude;
  const poiLat = data?.poi?.latitude;

  useEffect(() => {
    if (!poiId) {
      setResolvedDistrict({ code: "", name: "" });
      return;
    }
    if (storedDistrictName.trim()) {
      setResolvedDistrict({ code: storedDistrictCode, name: storedDistrictName });
      return;
    }
    if (cacheOnly || poiLng == null || poiLat == null) return;
    let cancelled = false;
    api
      .resolveLocation(poiLng, poiLat)
      .then((resolved) => {
        if (cancelled) return;
        setResolvedDistrict({
          code: resolved.district_code,
          name: resolved.district_name,
        });
      })
      .catch(console.error);
    return () => {
      cancelled = true;
    };
  }, [cacheOnly, poiId, poiLat, poiLng, storedDistrictCode, storedDistrictName]);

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
    const waitedSec =
      waitingSince === null ? 0 : Math.max(0, Math.floor((Date.now() - waitingSince) / 1000));
    return (
      <div className="daily-page empty-state">
        <h2>{data.message || "正在加载景点数据…"}</h2>
        <p className="muted">正在拉取推荐区域的景点，拿到第一个就会展示</p>
        {waitedSec > 0 && <p className="muted">已等待 {waitedSec} 秒</p>}
      </div>
    );
  }

  const poi = data.poi;
  const image = poi.cover_url || "https://picsum.photos/seed/mounting/1200/800";
  const placePoi = {
    ...poi,
    district_code: resolvedDistrict.code || poi.district_code,
    district_name: resolvedDistrict.name || poi.district_name,
  };
  const locationText = placeLabel(placePoi.province_name, placePoi.city_name, placePoi.district_name);

  return (
    <div className="daily-page">
      <img className="daily-image card" src={image} alt={poi.name} />
      <h1 className="daily-title">
        {onOpenExplore ? (
          <button
            type="button"
            className="daily-title-btn"
            title="在探索中查看"
            onClick={() => onOpenExplore(poi)}
          >
            {poi.name}
          </button>
        ) : (
          poi.name
        )}
      </h1>
      <p className="muted">
        {onOpenExplore ? (
          <button
            type="button"
            className="daily-title-btn"
            title="在探索中查看该地点"
            onClick={() => onOpenExplore(placePoi, "place")}
          >
            {locationText}
          </button>
        ) : (
          locationText
        )}
      </p>
    </div>
  );
}
