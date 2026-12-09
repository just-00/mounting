import { useEffect, useRef, useState, type CSSProperties } from "react";
import { classifyPoi, getSpotKindOption } from "../poiKind";
import type { PoiRecord } from "../types";

export function coverCandidates(poi: PoiRecord, amapKey: string): string[] {
  const urls: string[] = [];
  const cover = poi.cover_url.trim();
  const key = amapKey.trim();
  if (cover) {
    urls.push(cover);
    if (cover.startsWith("http://")) {
      urls.push(`https://${cover.slice("http://".length)}`);
    }
  }
  if (key && (poi.longitude !== 0 || poi.latitude !== 0)) {
    const params = new URLSearchParams({
      location: `${poi.longitude},${poi.latitude}`,
      zoom: "14",
      size: "216*168",
      scale: "2",
      key,
    });
    urls.push(`https://restapi.amap.com/v3/staticmap?${params.toString()}`);
  }
  return [...new Set(urls)];
}

export function ExplorePoiItem({
  poi,
  amapKey,
  onSelect,
}: {
  poi: PoiRecord;
  amapKey: string;
  onSelect: (poi: PoiRecord) => void;
}) {
  const kind = getSpotKindOption(classifyPoi(poi));
  const [thumb, setThumb] = useState<string | null>(() => coverCandidates(poi, amapKey)[0] ?? null);
  const candidatesRef = useRef(coverCandidates(poi, amapKey));

  useEffect(() => {
    const next = coverCandidates(poi, amapKey);
    candidatesRef.current = next;
    setThumb(next[0] ?? null);
  }, [amapKey, poi.cover_url, poi.latitude, poi.longitude, poi.poi_id]);

  return (
    <button type="button" className="explore-poi-item" onClick={() => onSelect(poi)}>
      {thumb ? (
        <img
          src={thumb}
          alt=""
          onError={() => {
            const [, ...rest] = candidatesRef.current;
            candidatesRef.current = rest;
            setThumb(rest[0] ?? null);
          }}
        />
      ) : (
        <div className="explore-poi-thumb" style={{ color: kind.color }}>
          {kind.label}
        </div>
      )}
      <div>
        <strong>{poi.name}</strong>
        <div className="explore-poi-kind" style={{ "--poi-color": kind.color } as CSSProperties}>
          <span className="kind-dot" />
          {kind.label}
        </div>
        <div className="muted">
          {poi.address || `${poi.province_name} · ${poi.city_name}`}
        </div>
      </div>
    </button>
  );
}
