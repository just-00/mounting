import { useEffect, useRef } from "react";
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
  pois: PoiRecord[];
  selectedPoiId?: string | null;
  onSelectPoi: (poi: PoiRecord) => void;
}

function validPois(pois: PoiRecord[]) {
  return pois.filter((poi) => poi.latitude !== 0 || poi.longitude !== 0);
}

export function AmapView({
  amapKey,
  center,
  pois,
  selectedPoiId,
  onSelectPoi,
}: Props) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const mapRef = useRef<any>(null);
  const markersRef = useRef<any[]>([]);
  const onSelectPoiRef = useRef(onSelectPoi);
  const poisSignatureRef = useRef("");

  useEffect(() => {
    onSelectPoiRef.current = onSelectPoi;
  }, [onSelectPoi]);

  useEffect(() => {
    if (!amapKey || !containerRef.current) return;

    let cancelled = false;
    const visiblePois = validPois(pois);
    const signature = visiblePois.map((poi) => poi.poi_id).join("|");
    const poisChanged = signature !== poisSignatureRef.current;
    if (poisChanged) {
      poisSignatureRef.current = signature;
    }

    const load = async () => {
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
        mapRef.current = new window.AMap.Map(containerRef.current, {
          zoom: 11,
          center,
          viewMode: "2D",
        });
      }

      markersRef.current.forEach((marker) => marker.setMap(null));
      markersRef.current = visiblePois.map((poi) => {
        const marker = new window.AMap.Marker({
          position: [poi.longitude, poi.latitude],
          title: poi.name,
        });
        marker.on("click", () => onSelectPoiRef.current(poi));
        marker.setMap(mapRef.current);
        if (poi.poi_id === selectedPoiId) {
          marker.setAnimation("AMAP_ANIMATION_BOUNCE");
        }
        return marker;
      });

      if (selectedPoiId) {
        const selected = visiblePois.find((poi) => poi.poi_id === selectedPoiId);
        if (selected) {
          mapRef.current.setZoomAndCenter(13, [selected.longitude, selected.latitude]);
          return;
        }
      }

      if (poisChanged && visiblePois.length > 1) {
        mapRef.current.setFitView(markersRef.current, false, [40, 40, 40, 40]);
      } else if (poisChanged && visiblePois.length === 1) {
        const poi = visiblePois[0];
        mapRef.current.setZoomAndCenter(11, [poi.longitude, poi.latitude]);
      } else if (poisChanged) {
        mapRef.current.setCenter(center);
      }
    };

    load().catch(console.error);
    return () => {
      cancelled = true;
    };
  }, [amapKey, pois, selectedPoiId, center]);

  if (!amapKey) {
    return (
      <div className="map-container card empty-state">
        请先在设置中配置高德 API Key
      </div>
    );
  }

  return <div ref={containerRef} className="map-container" />;
}
