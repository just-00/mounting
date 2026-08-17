import { useCallback, useEffect, useRef, useState } from "react";
import { classifyPoi, getSpotKindOption } from "../poiKind";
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
  onClearPoi?: () => void;
}

function validPois(pois: PoiRecord[]) {
  return pois.filter((poi) => poi.latitude !== 0 || poi.longitude !== 0);
}

function poisForMap(
  pois: PoiRecord[],
  selectedPoiId?: string | null,
) {
  const mapped = validPois(pois);
  if (selectedPoiId && !mapped.some((poi) => poi.poi_id === selectedPoiId)) {
    const selected = validPois(pois).find((poi) => poi.poi_id === selectedPoiId);
    if (selected) return [selected, ...mapped];
  }
  return mapped;
}

function escapeHtml(text: string) {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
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
  onClearPoi,
}: Props) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const mapRef = useRef<any>(null);
  const markersRef = useRef<any[]>([]);
  const onSelectPoiRef = useRef(onSelectPoi);
  const onClearPoiRef = useRef(onClearPoi);
  const markerClickRef = useRef(false);
  const lastViewRef = useRef<{
    center: [number, number];
    zoom: number;
    selectedPoiId?: string | null;
  }>({ center, zoom, selectedPoiId: undefined });
  const [mapReady, setMapReady] = useState(false);

  useEffect(() => {
    onSelectPoiRef.current = onSelectPoi;
  }, [onSelectPoi]);

  useEffect(() => {
    onClearPoiRef.current = onClearPoi;
  }, [onClearPoi]);

  const syncMap = useCallback(() => {
    const map = mapRef.current;
    if (!mapReady || !map || !window.AMap) return;

    const visiblePois = poisForMap(pois, selectedPoiId);
    safeMapCall(() => {
      markersRef.current.forEach((marker) => marker.setMap(null));
      markersRef.current = visiblePois.map((poi) => {
        const selected = poi.poi_id === selectedPoiId;
        const kind = getSpotKindOption(classifyPoi(poi));
        const marker = new window.AMap.Marker({
          position: [poi.longitude, poi.latitude],
          title: poi.name,
          offset: new window.AMap.Pixel(-10, -10),
          zIndex: selected ? 120 : 100,
          content: `<div class="poi-marker${selected ? " is-selected" : ""}" style="--poi-color:${kind.color}"><span class="poi-marker-pin"></span><span class="poi-label">${escapeHtml(poi.name)}</span></div>`,
        });
        marker.on("click", () => {
          markerClickRef.current = true;
          onSelectPoiRef.current(poi);
          window.setTimeout(() => {
            markerClickRef.current = false;
          }, 50);
        });
        marker.setMap(map);
        return marker;
      });

      const last = lastViewRef.current;
      const centerChanged =
        last.center[0] !== center[0] || last.center[1] !== center[1];
      const zoomChanged = last.zoom !== zoom;
      const selectedChanged = last.selectedPoiId !== selectedPoiId;

      if (selectedPoiId && selectedChanged) {
        const selected = visiblePois.find((poi) => poi.poi_id === selectedPoiId);
        if (selected) {
          map.setZoomAndCenter(13, [selected.longitude, selected.latitude]);
        }
      } else if (centerChanged || zoomChanged || last.selectedPoiId === undefined) {
        map.setZoomAndCenter(zoom, center);
      }

      lastViewRef.current = { center, zoom, selectedPoiId };
      map.resize();
    });
  }, [mapReady, pois, center, selectedPoiId, zoom]);

  useEffect(() => {
    if (!amapKey || !containerRef.current) return;

    let cancelled = false;
    let readyTimer: number | undefined;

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
        const markReady = () => {
          if (!cancelled) setMapReady(true);
        };
        map.on("complete", markReady);
        readyTimer = window.setTimeout(markReady, 800);
      } else if (!cancelled) {
        setMapReady(true);
      }
    };

    ensureMap().catch(console.error);
    return () => {
      cancelled = true;
      if (readyTimer !== undefined) {
        window.clearTimeout(readyTimer);
      }
    };
  }, [amapKey]);

  useEffect(() => {
    syncMap();
  }, [syncMap]);

  useEffect(() => {
    const map = mapRef.current;
    if (!mapReady || !map) return;

    const onMapClick = () => {
      if (markerClickRef.current) {
        markerClickRef.current = false;
        return;
      }
      onClearPoiRef.current?.();
    };
    map.on("click", onMapClick);
    return () => {
      map.off("click", onMapClick);
    };
  }, [mapReady]);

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
