import { useCallback, useEffect, useRef, useState } from "react";
import type { PoiRecord } from "../types";

declare global {
  interface Window {
    AMap: any;
    _AMapSecurityConfig?: { securityJsCode?: string };
  }
}

interface Props {
  amapKey: string;
  center: [number, number];
  zoom?: number;
  pois: PoiRecord[];
  selectedPoiId?: string | null;
  onSelectPoi: (poi: PoiRecord) => void;
}

function validPois(pois: PoiRecord[]) {
  return pois.filter((poi) => poi.latitude !== 0 || poi.longitude !== 0);
}

function distanceKm(lng1: number, lat1: number, lng2: number, lat2: number) {
  const toRad = (value: number) => (value * Math.PI) / 180;
  const dLat = toRad(lat2 - lat1);
  const dLng = toRad(lng2 - lng1);
  const a =
    Math.sin(dLat / 2) ** 2 +
    Math.cos(toRad(lat1)) * Math.cos(toRad(lat2)) * Math.sin(dLng / 2) ** 2;
  return 6371 * 2 * Math.atan2(Math.sqrt(a), Math.sqrt(1 - a));
}

function poisForMap(pois: PoiRecord[], center: [number, number]) {
  const valid = validPois(pois);
  if (!valid.length) return valid;

  const nearby = valid.filter(
    (poi) => distanceKm(center[0], center[1], poi.longitude, poi.latitude) <= 120,
  );
  if (nearby.length) return nearby;

  return [...valid]
    .sort(
      (a, b) =>
        distanceKm(center[0], center[1], a.longitude, a.latitude) -
        distanceKm(center[0], center[1], b.longitude, b.latitude),
    )
    .slice(0, 80);
}

function safeMapCall(fn: () => void) {
  try {
    fn();
  } catch (err) {
    console.error("[AmapView]", err);
  }
}

export function AmapView({
  amapKey,
  center,
  zoom = 11,
  pois,
  selectedPoiId,
  onSelectPoi,
}: Props) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const mapRef = useRef<any>(null);
  const markersRef = useRef<any[]>([]);
  const onSelectPoiRef = useRef(onSelectPoi);
  const [mapReady, setMapReady] = useState(false);

  useEffect(() => {
    onSelectPoiRef.current = onSelectPoi;
  }, [onSelectPoi]);

  const syncMap = useCallback(() => {
    const map = mapRef.current;
    if (!mapReady || !map || !window.AMap) return;

    const visiblePois = poisForMap(pois, center);
    safeMapCall(() => {
      markersRef.current.forEach((marker) => marker.setMap(null));
      markersRef.current = visiblePois.map((poi) => {
        const marker = new window.AMap.Marker({
          position: [poi.longitude, poi.latitude],
          title: poi.name,
          zIndex: poi.poi_id === selectedPoiId ? 120 : 100,
        });
        marker.on("click", () => onSelectPoiRef.current(poi));
        marker.setMap(map);
        return marker;
      });

      if (selectedPoiId) {
        const selected = visiblePois.find((poi) => poi.poi_id === selectedPoiId);
        if (selected) {
          map.setZoomAndCenter(13, [selected.longitude, selected.latitude]);
        }
      } else {
        map.setZoomAndCenter(zoom, center);
      }
      map.resize();
    });
  }, [mapReady, pois, center, selectedPoiId, zoom]);

  useEffect(() => {
    if (!amapKey || !containerRef.current) return;

    let cancelled = false;

    const ensureMap = async () => {
      if (!window.AMap) {
        await new Promise<void>((resolve, reject) => {
          const script = document.createElement("script");
          script.src = `https://webapi.amap.com/maps?v=2.0&key=${amapKey}`;
          script.onload = () => resolve();
          script.onerror = () => reject(new Error("高德地图加载失败"));
          document.head.appendChild(script);
        });
      }
      if (cancelled || !containerRef.current) return;

      if (!mapRef.current) {
        const map = new window.AMap.Map(containerRef.current, {
          zoom,
          center,
          viewMode: "2D",
        });
        mapRef.current = map;
        map.on("complete", () => {
          if (!cancelled) setMapReady(true);
        });
      } else if (!cancelled) {
        setMapReady(true);
      }
    };

    ensureMap().catch(console.error);
    return () => {
      cancelled = true;
    };
  }, [amapKey]);

  useEffect(() => {
    syncMap();
  }, [syncMap]);

  useEffect(() => {
    const container = containerRef.current;
    const map = mapRef.current;
    if (!container || !map || !mapReady) return;

    const observer = new ResizeObserver(() => {
      safeMapCall(() => map.resize());
    });
    observer.observe(container);
    return () => observer.disconnect();
  }, [amapKey, mapReady]);

  if (!amapKey) {
    return (
      <div className="map-container card empty-state">
        请先在设置中配置高德 API Key
      </div>
    );
  }

  return <div ref={containerRef} className="map-container" />;
}
