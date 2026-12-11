import { describe, expect, it, vi } from "vitest";
import {
  isCoarseExploreLocation,
  pointFromCitySearchResult,
  readExploreCoordinates,
  resolveBrowserCoordinates,
  type GeoPoint,
} from "./locateProvince";

const POINT: GeoPoint = { longitude: 118.78, latitude: 32.04 };
const PRECISE: GeoPoint = { ...POINT, accuracyMeters: 40 };
const COARSE: GeoPoint = { ...POINT, accuracyMeters: 20_000 };
const PRECISE_FIX: GeoPoint = { longitude: 118.79, latitude: 32.05, accuracyMeters: 25 };
const WIN_UA = "Mozilla/5.0 (Windows NT 10.0; Win64; x64)";
const MAC_UA = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)";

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
  it("uses native coordinates on Mac when available", async () => {
    const native = vi.fn(async () => POINT);
    const point = await readExploreCoordinates({
      amapKey: "key",
      getNativeLocation: native,
      getBrowserLocation: async () => {
        throw new Error("browser should not run");
      },
      getAmapLocation: async () => {
        throw new Error("amap should not run");
      },
      userAgent: MAC_UA,
    });
    expect(point).toEqual({ ...POINT, source: "native" });
    expect(native).toHaveBeenCalled();
  });

  it("skips native location on Windows and uses browser geolocation", async () => {
    const native = vi.fn(async () => {
      throw new Error("当前系统不支持原生定位");
    });
    const point = await readExploreCoordinates({
      amapKey: "key",
      getNativeLocation: native,
      getBrowserLocation: async () => POINT,
      getAmapLocation: async () => {
        throw new Error("amap should not run");
      },
      userAgent: WIN_UA,
    });
    expect(point).toEqual({ ...POINT, source: "browser" });
    expect(native).not.toHaveBeenCalled();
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
      userAgent: WIN_UA,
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
      userAgent: MAC_UA,
    });
    expect(point).toEqual({ ...POINT, source: "city" });
  });

  it("does not request high-accuracy GPS when the quick fix is precise enough", async () => {
    const precise = vi.fn(async () => {
      throw new Error("precise should not run");
    });
    const point = await readExploreCoordinates({
      amapKey: "key",
      getNativeLocation: async () => {
        throw new Error("native should not run");
      },
      getBrowserLocation: async () => PRECISE,
      getPreciseBrowserLocation: precise,
      getAmapLocation: async () => {
        throw new Error("amap should not run");
      },
      userAgent: WIN_UA,
    });
    expect(point).toEqual({ ...PRECISE, source: "browser" });
    expect(precise).not.toHaveBeenCalled();
  });

  it("follows a coarse quick fix with high-accuracy GPS", async () => {
    const point = await readExploreCoordinates({
      amapKey: "key",
      getNativeLocation: async () => {
        throw new Error("native should not run");
      },
      getBrowserLocation: async () => COARSE,
      getPreciseBrowserLocation: async () => PRECISE_FIX,
      getAmapLocation: async () => {
        throw new Error("amap should not run");
      },
      userAgent: WIN_UA,
    });
    expect(point).toEqual({ ...PRECISE_FIX, source: "browser" });
  });

  it("keeps the coarse quick fix when high-accuracy GPS fails", async () => {
    const point = await readExploreCoordinates({
      amapKey: "key",
      getNativeLocation: async () => {
        throw new Error("native should not run");
      },
      getBrowserLocation: async () => COARSE,
      getPreciseBrowserLocation: async () => {
        throw new Error("高精度超时");
      },
      getAmapLocation: async () => {
        throw new Error("amap should not run");
      },
      userAgent: WIN_UA,
    });
    expect(point).toEqual({ ...COARSE, source: "browser" });
  });
});

describe("resolveBrowserCoordinates", () => {
  it("returns the quick fix when it is not coarse", async () => {
    const precise = vi.fn(async () => PRECISE_FIX);
    const point = await resolveBrowserCoordinates(async () => PRECISE, precise);
    expect(point).toEqual({ ...PRECISE, source: "browser" });
    expect(precise).not.toHaveBeenCalled();
  });

  it("uses the precise fix when the quick one is coarse", async () => {
    const point = await resolveBrowserCoordinates(
      async () => COARSE,
      async () => PRECISE_FIX,
    );
    expect(point).toEqual({ ...PRECISE_FIX, source: "browser" });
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
