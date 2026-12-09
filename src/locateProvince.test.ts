import { describe, expect, it, vi } from "vitest";
import {
  isCoarseExploreLocation,
  pointFromCitySearchResult,
  readExploreCoordinates,
  type GeoPoint,
} from "./locateProvince";

const POINT: GeoPoint = { longitude: 118.78, latitude: 32.04 };

describe("pointFromCitySearchResult", () => {
  it("uses bounds center when present", () => {
    expect(
      pointFromCitySearchResult({
        bounds: { getCenter: () => ({ lng: 121.47, lat: 31.23 }) },
      }),
    ).toEqual({ longitude: 121.47, latitude: 31.23 });
  });

  it("falls back to the IP rectangle midpoint", () => {
    expect(
      pointFromCitySearchResult({
        rectangle: "118.0,31.0;120.0,33.0",
      }),
    ).toEqual({ longitude: 119, latitude: 32 });
  });
});

describe("readExploreCoordinates", () => {
  it("uses native coordinates when available", async () => {
    const point = await readExploreCoordinates({
      amapKey: "key",
      getNativeLocation: async () => POINT,
      getBrowserLocation: async () => {
        throw new Error("browser should not run");
      },
      getAmapLocation: async () => {
        throw new Error("amap should not run");
      },
      userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64)",
    });
    expect(point).toEqual({ ...POINT, source: "native" });
  });

  it("falls through Windows native stub to browser geolocation", async () => {
    const point = await readExploreCoordinates({
      amapKey: "key",
      getNativeLocation: async () => {
        throw new Error("当前系统不支持原生定位");
      },
      getBrowserLocation: async () => POINT,
      getAmapLocation: async () => {
        throw new Error("amap should not run");
      },
      userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64)",
    });
    expect(point).toEqual({ ...POINT, source: "browser" });
  });

  it("does not wait forever on a hanging browser callback", { timeout: 15_000 }, async () => {
    const started = Date.now();
    const amap = vi.fn(async () => POINT);
    const point = await readExploreCoordinates({
      amapKey: "key",
      getNativeLocation: async () => {
        throw new Error("当前系统不支持原生定位");
      },
      getBrowserLocation: () => new Promise(() => {}),
      getAmapLocation: amap,
      userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64)",
    });
    expect(point).toEqual({ ...POINT, source: "city" });
    expect(amap).toHaveBeenCalled();
    expect(Date.now() - started).toBeLessThan(12_000);
  });

  it("uses AMap IP city center on Mac unbundled builds", async () => {
    const point = await readExploreCoordinates({
      amapKey: "key",
      getNativeLocation: async () => {
        throw new Error(
          "当前是开发模式，macOS 不会弹出定位权限。请打开打包后的走山.app，或直接手动勾选省份。",
        );
      },
      getBrowserLocation: async () => {
        throw new Error("browser should not run");
      },
      getAmapLocation: async () => POINT,
      userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)",
    });
    expect(point).toEqual({ ...POINT, source: "city" });
  });
});

describe("isCoarseExploreLocation", () => {
  it("treats IP city search as coarse", () => {
    expect(isCoarseExploreLocation({ ...POINT, source: "city" })).toBe(true);
  });

  it("treats kilometer-scale browser accuracy as coarse", () => {
    expect(
      isCoarseExploreLocation({ ...POINT, source: "browser", accuracyMeters: 20_000 }),
    ).toBe(true);
    expect(
      isCoarseExploreLocation({ ...POINT, source: "browser", accuracyMeters: 40 }),
    ).toBe(false);
  });
});
