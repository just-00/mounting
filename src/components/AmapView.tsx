import { useCallback, useEffect, useRef, useState } from "react";
import { classifyPoi, getSpotKindOption, validPois } from "../poiKind";
import type { PoiRecord } from "../types";

declare global {
  interface Window {
    AMap: any;
    _AMapSecurityConfig?: { securityJsCode?: string };
  }
}

export type MapViewBounds = {
  minLng: number;
  minLat: number;
  maxLng: number;
  maxLat: number;
};

interface Props {
  amapKey: string;
  center: [number, number];
  zoom?: number;
  recenterToken?: number;
  userLocation?: [number, number] | null;
  userLocationSelected?: boolean;
  pois: PoiRecord[];
  selectedPoiId?: string | null;
  onSelectPoi: (poi: PoiRecord) => void;
  onSelectUserLocation?: () => void;
  onClearPoi?: () => void;
  onViewChange?: (bounds: MapViewBounds, center: [number, number], zoom: number) => void;
}

const MAP_MARKER_LIMIT = 80;

function poiInBounds(poi: PoiRecord, map: any) {
  const bounds = map?.getBounds?.();
  if (!bounds) return true;
  const sw = bounds.getSouthWest?.();
  const ne = bounds.getNorthEast?.();
  if (!sw || !ne) return true;
  const minLng = Number(sw.lng);
  const minLat = Number(sw.lat);
  const maxLng = Number(ne.lng);
  const maxLat = Number(ne.lat);
  return (
    poi.longitude >= minLng &&
    poi.longitude <= maxLng &&
    poi.latitude >= minLat &&
    poi.latitude <= maxLat
  );
}

function poisForMap(pois: PoiRecord[], selectedPoiId: string | null | undefined, map?: any) {
  const mapped = validPois(pois);
  const selected = selectedPoiId
    ? mapped.find((poi) => poi.poi_id === selectedPoiId) ??
      validPois(pois).find((poi) => poi.poi_id === selectedPoiId)
    : undefined;
  let list = mapped;
  if (map) {
    const inView = list.filter((poi) => poiInBounds(poi, map));
    if (inView.length) list = inView;
  }
  if (list.length > MAP_MARKER_LIMIT) {
    list = list.slice(0, MAP_MARKER_LIMIT);
  }
  if (selected && !list.some((poi) => poi.poi_id === selected.poi_id)) {
    list = [selected, ...list.slice(0, MAP_MARKER_LIMIT - 1)];
  }
  return list;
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

function containerHasSize(el: HTMLElement) {
  return el.clientWidth >= 16 && el.clientHeight >= 16;
}

let amapLoader: Promise<void> | null = null;

export function preloadAmapScript(amapKey: string) {
  return loadAmapScript(amapKey);
}

function loadAmapScript(amapKey: string) {
  if (!amapKey) return Promise.resolve();
  if (window.AMap) return Promise.resolve();
  if (amapLoader) return amapLoader;
  amapLoader = new Promise<void>((resolve, reject) => {
    const script = document.createElement("script");
    script.async = true;
    script.src = `https://webapi.amap.com/maps?v=2.0&key=${amapKey}`;
    script.onload = () => resolve();
    script.onerror = () => {
      amapLoader = null;
      reject(new Error("高德地图加载失败"));
    };
    document.head.appendChild(script);
  });
  return amapLoader;
}

function readMapView(map: any): { bounds: MapViewBounds; center: [number, number]; zoom: number } | null {
  const bounds = map.getBounds?.();
  const mapCenter = map.getCenter?.();
  if (!bounds || !mapCenter) return null;
  const sw = bounds.getSouthWest?.();
  const ne = bounds.getNorthEast?.();
  if (!sw || !ne) return null;
  return {
    bounds: {
      minLng: Number(sw.lng),
      minLat: Number(sw.lat),
      maxLng: Number(ne.lng),
      maxLat: Number(ne.lat),
    },
    center: [Number(mapCenter.lng), Number(mapCenter.lat)],
    zoom: Number(map.getZoom?.() ?? 11),
  };
}

export function AmapView({
  amapKey,
  center,
  zoom = 11,
  recenterToken = 0,
  userLocation = null,
  userLocationSelected = false,
  pois,
  selectedPoiId,
  onSelectPoi,
  onSelectUserLocation,
  onClearPoi,
  onViewChange,
}: Props) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const mapRef = useRef<any>(null);
  const markersRef = useRef<any[]>([]);
  const userMarkerRef = useRef<any>(null);
  const onSelectPoiRef = useRef(onSelectPoi);
  const onSelectUserLocationRef = useRef(onSelectUserLocation);
  const onClearPoiRef = useRef(onClearPoi);
  const onViewChangeRef = useRef(onViewChange);
  const markerClickRef = useRef(false);
  const lastPropsRef = useRef<{
    center: [number, number];
    zoom: number;
    selectedPoiId?: string | null;
    recenterToken: number;
  }>({ center, zoom, selectedPoiId: undefined, recenterToken: 0 });
  const ignoringViewRef = useRef(false);
  const markerKeyRef = useRef("");
  const updateMarkersRef = useRef<() => void>(() => {});
  const [mapReady, setMapReady] = useState(false);

  useEffect(() => {
    onSelectPoiRef.current = onSelectPoi;
  }, [onSelectPoi]);

  useEffect(() => {
    onSelectUserLocationRef.current = onSelectUserLocation;
  }, [onSelectUserLocation]);

  useEffect(() => {
    onClearPoiRef.current = onClearPoi;
  }, [onClearPoi]);

  useEffect(() => {
    onViewChangeRef.current = onViewChange;
  }, [onViewChange]);

  const centerRef = useRef(center);
  const zoomRef = useRef(zoom);
  centerRef.current = center;
  zoomRef.current = zoom;

  const applyCamera = useCallback(
    (nextZoom: number, nextCenter: [number, number]) => {
      const map = mapRef.current;
      if (!map) return;
      ignoringViewRef.current = true;
      safeMapCall(() => map.setZoomAndCenter(nextZoom, nextCenter, true));
      window.setTimeout(() => {
        ignoringViewRef.current = false;
        updateMarkersRef.current();
      }, 80);
    },
    [],
  );

  const updateMarkers = useCallback(() => {
    const map = mapRef.current;
    if (!mapReady || !map || !window.AMap || ignoringViewRef.current) return;

    const visiblePois = poisForMap(pois, selectedPoiId, map);
    const markerKey = `${selectedPoiId ?? ""}|${visiblePois.map((poi) => poi.poi_id).join(",")}`;
    if (markerKeyRef.current === markerKey) return;
    markerKeyRef.current = markerKey;
    safeMapCall(() => {
      markersRef.current.forEach((marker) => marker.setMap(null));
      markersRef.current = [];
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
    });
  }, [mapReady, pois, selectedPoiId]);

  updateMarkersRef.current = updateMarkers;

  useEffect(() => {
    updateMarkers();
  }, [updateMarkers]);

  useEffect(() => {
    const map = mapRef.current;
    if (!mapReady || !map || !window.AMap) return;
    safeMapCall(() => {
      if (userMarkerRef.current) {
        userMarkerRef.current.setMap(null);
        userMarkerRef.current = null;
      }
      if (!userLocation) return;
      const marker = new window.AMap.Marker({
        position: userLocation,
        title: "当前位置",
        offset: new window.AMap.Pixel(-13, -32),
        zIndex: userLocationSelected ? 160 : 140,
        cursor: "pointer",
        content: `<div class="user-location-marker${userLocationSelected ? " is-selected" : ""}"><img class="user-location-pin" src="https://webapi.amap.com/theme/v1.3/markers/n/mark_b.png" alt=""><span class="poi-label">当前位置</span></div>`,
      });
      marker.on("click", () => {
        markerClickRef.current = true;
        onSelectUserLocationRef.current?.();
        window.setTimeout(() => {
          markerClickRef.current = false;
        }, 50);
      });
      marker.setMap(map);
      userMarkerRef.current = marker;
    });
  }, [mapReady, userLocation, userLocationSelected]);

  useEffect(() => {
    const map = mapRef.current;
    if (!map) return;

    const last = lastPropsRef.current;
    const recenterChanged = last.recenterToken !== recenterToken;
    if (recenterChanged) {
      const mapCenter = map.getCenter?.();
      const mapZoom = Number(map.getZoom?.() ?? zoom);
      const alreadyThere =
        mapCenter &&
        Math.abs(Number(mapCenter.lng) - center[0]) < 0.0004 &&
        Math.abs(Number(mapCenter.lat) - center[1]) < 0.0004 &&
        Math.abs(mapZoom - zoom) < 0.15;
      if (!alreadyThere) applyCamera(zoom, center);
    }
    lastPropsRef.current = { center, zoom, selectedPoiId, recenterToken };
  }, [applyCamera, center, recenterToken, selectedPoiId, zoom]);

  useEffect(() => {
    if (!amapKey) return;
    const container = containerRef.current;
    if (!container) return;

    let cancelled = false;
    let readyTimer: number | undefined;
    let creating = false;
    let lastSize = { width: 0, height: 0 };

    const createMap = async () => {
      if (cancelled || mapRef.current || creating || !containerHasSize(container)) return;
      creating = true;
      try {
        await loadAmapScript(amapKey);
        if (cancelled || mapRef.current || !containerHasSize(container) || !window.AMap) return;
        const map = new window.AMap.Map(container, {
          zoom: zoomRef.current,
          center: centerRef.current,
          viewMode: "2D",
          features: ["bg", "road"],
          animateEnable: false,
          jogEnable: false,
          pitchEnable: false,
          rotateEnable: false,
          buildingAnimation: false,
          showIndoorMap: false,
        });
        mapRef.current = map;
        lastSize = { width: container.clientWidth, height: container.clientHeight };
        safeMapCall(() => map.resize());
        lastPropsRef.current = {
          center: centerRef.current,
          zoom: zoomRef.current,
          selectedPoiId: undefined,
          recenterToken,
        };
        const markReady = () => {
          if (cancelled) return;
          safeMapCall(() => map.resize());
          setMapReady(true);
        };
        map.on("complete", markReady);
        readyTimer = window.setTimeout(markReady, 2200);
      } catch (err) {
        console.error("[AmapView]", err);
      } finally {
        creating = false;
      }
    };

    const observer = new ResizeObserver(() => {
      if (!mapRef.current) {
        void createMap();
        return;
      }
      const width = container.clientWidth;
      const height = container.clientHeight;
      if (width === lastSize.width && height === lastSize.height) return;
      lastSize = { width, height };
      if (ignoringViewRef.current) return;
      safeMapCall(() => mapRef.current.resize());
    });
    observer.observe(container);
    void createMap();

    return () => {
      cancelled = true;
      observer.disconnect();
      if (readyTimer !== undefined) {
        window.clearTimeout(readyTimer);
      }
      markersRef.current.forEach((marker) => {
        safeMapCall(() => marker.setMap(null));
      });
      markersRef.current = [];
      markerKeyRef.current = "";
      if (userMarkerRef.current) {
        safeMapCall(() => userMarkerRef.current.setMap(null));
        userMarkerRef.current = null;
      }
      if (mapRef.current) {
        const map = mapRef.current;
        mapRef.current = null;
        safeMapCall(() => map.destroy());
      }
      setMapReady(false);
    };
  }, [amapKey]);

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
    const emitView = () => {
      if (ignoringViewRef.current) return;
      const view = readMapView(map);
      if (!view) return;
      onViewChangeRef.current?.(view.bounds, view.center, view.zoom);
      updateMarkers();
    };
    map.on("click", onMapClick);
    map.on("moveend", emitView);
    map.on("zoomend", emitView);
    emitView();
    return () => {
      map.off("click", onMapClick);
      map.off("moveend", emitView);
      map.off("zoomend", emitView);
    };
  }, [mapReady, updateMarkers]);

  if (!amapKey) {
    return (
      <div className="map-container card empty-state">
        请先在设置中配置高德 API Key
      </div>
    );
  }

  return <div ref={containerRef} className="map-container" />;
}
