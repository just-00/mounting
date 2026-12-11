import { preloadAmapScript } from "./components/AmapView";
import {
  LOCATE_TIMEOUTS_MS,
  shouldTryBrowserGeolocation,
  shouldTryNativeLocation,
  withTimeout,
} from "./locateAttempts";

export type GeoPoint = {
  longitude: number;
  latitude: number;
  accuracyMeters?: number;
  source?: "native" | "browser" | "city";
};

/** Network/IP city fixes are often 10–50km; do not treat them as a street-level pin. */
export const COARSE_LOCATION_ACCURACY_M = 8_000;

export function isCoarseExploreLocation(point: GeoPoint): boolean {
  if (point.source === "city") return true;
  const accuracy = point.accuracyMeters;
  return typeof accuracy === "number" && Number.isFinite(accuracy) && accuracy >= COARSE_LOCATION_ACCURACY_M;
}


function plugin(name: string): Promise<void> {
  return new Promise((resolve, reject) => {
    if (!window.AMap) {
      reject(new Error("高德 JS API 未加载"));
      return;
    }
    window.AMap.plugin(name, () => resolve());
  });
}

function getLocalCityProvince(): Promise<string> {
  return new Promise((resolve, reject) => {
    const citySearch = new window.AMap.CitySearch();
    citySearch.getLocalCity((status: string, result: { info?: string; province?: string }) => {
      const province = result?.province?.trim();
      if (status === "complete" && province && province !== "[]") {
        resolve(province);
        return;
      }
      reject(new Error(result?.info || "高德城市定位失败"));
    });
  });
}

function pointFromUnknown(value: unknown): GeoPoint | null {
  if (!value || typeof value !== "object") return null;
  const record = value as { lng?: unknown; lat?: unknown; longitude?: unknown; latitude?: unknown };
  const lng = Number(record.lng ?? record.longitude ?? (Array.isArray(value) ? value[0] : undefined));
  const lat = Number(record.lat ?? record.latitude ?? (Array.isArray(value) ? value[1] : undefined));
  if (!Number.isFinite(lng) || !Number.isFinite(lat)) return null;
  if (Math.abs(lng) < Number.EPSILON && Math.abs(lat) < Number.EPSILON) return null;
  return { longitude: lng, latitude: lat };
}

export function pointFromCitySearchResult(result: {
  bounds?: { getCenter?: () => unknown };
  center?: unknown;
  position?: unknown;
  rectangle?: string;
  info?: string;
}): GeoPoint | null {
  const fromBounds = pointFromUnknown(result.bounds?.getCenter?.());
  if (fromBounds) return fromBounds;
  const fromCenter = pointFromUnknown(result.center) ?? pointFromUnknown(result.position);
  if (fromCenter) return fromCenter;
  const parts = String(result.rectangle ?? "")
    .split(/[,;]/)
    .map(Number);
  if (parts.length >= 4 && parts.every(Number.isFinite)) {
    return {
      longitude: (parts[0] + parts[2]) / 2,
      latitude: (parts[1] + parts[3]) / 2,
    };
  }
  return null;
}

function getLocalCityCoordinates(): Promise<GeoPoint> {
  return new Promise((resolve, reject) => {
    const citySearch = new window.AMap.CitySearch();
    citySearch.getLocalCity((status: string, result: Parameters<typeof pointFromCitySearchResult>[0]) => {
      const point = status === "complete" ? pointFromCitySearchResult(result ?? {}) : null;
      if (point) {
        resolve(point);
        return;
      }
      reject(new Error(result?.info || "高德城市定位失败"));
    });
  });
}

export async function locateRawProvince(amapKey: string): Promise<string> {
  await withTimeout(preloadAmapScript(amapKey), 8000, "高德 JS API 加载");
  await withTimeout(plugin("AMap.CitySearch"), 8000, "高德城市定位插件");
  return withTimeout(getLocalCityProvince(), 10_000, "高德城市定位");
}

export async function locateAmapCityCoordinates(amapKey: string): Promise<GeoPoint> {
  if (!amapKey.trim()) {
    throw new Error("高德 API Key 未配置");
  }
  await withTimeout(preloadAmapScript(amapKey), 8000, "高德 JS API 加载");
  await withTimeout(plugin("AMap.CitySearch"), 8000, "高德城市定位插件");
  return withTimeout(getLocalCityCoordinates(), 10_000, "高德城市定位");
}

export function geolocationErrorMessage(err: unknown): string {
  if (err && typeof err === "object" && "code" in err) {
    const code = Number((err as GeolocationPositionError).code);
    if (code === 1) return "定位权限被拒绝，请在系统设置中开启位置服务";
    if (code === 2) return "暂时无法获取位置";
    if (code === 3) return "定位超时";
  }
  return err instanceof Error ? err.message : String(err || "浏览器定位失败");
}

function requestBrowserCoordinates(options: PositionOptions): Promise<GeoPoint> {
  return new Promise((resolve, reject) => {
    if (!navigator.geolocation) {
      reject(new Error("浏览器定位不可用"));
      return;
    }
    navigator.geolocation.getCurrentPosition(
      (pos) =>
        resolve({
          longitude: pos.coords.longitude,
          latitude: pos.coords.latitude,
          accuracyMeters: pos.coords.accuracy,
          source: "browser",
        }),
      (err) => reject(new Error(geolocationErrorMessage(err))),
      options,
    );
  });
}

export async function resolveBrowserCoordinates(
  getQuick: () => Promise<GeoPoint>,
  getPrecise: () => Promise<GeoPoint>,
): Promise<GeoPoint> {
  let quick: GeoPoint | null = null;
  try {
    quick = await getQuick();
    if (!isCoarseExploreLocation(quick)) {
      return { ...quick, source: quick.source ?? "browser" };
    }
  } catch {
    // Fall through to a high-accuracy fix.
  }
  try {
    const precise = await getPrecise();
    return { ...precise, source: precise.source ?? "browser" };
  } catch (error) {
    if (quick) return { ...quick, source: quick.source ?? "browser" };
    throw error;
  }
}

export function getBrowserCoordinates(): Promise<GeoPoint> {
  return resolveBrowserCoordinates(
    () =>
      withTimeout(
        requestBrowserCoordinates({
          enableHighAccuracy: false,
          timeout: LOCATE_TIMEOUTS_MS.browserQuick,
          maximumAge: 60_000,
        }),
        LOCATE_TIMEOUTS_MS.browserQuick,
        "浏览器定位",
      ),
    () =>
      withTimeout(
        requestBrowserCoordinates({
          enableHighAccuracy: true,
          timeout: LOCATE_TIMEOUTS_MS.browserPrecise,
          maximumAge: 0,
        }),
        LOCATE_TIMEOUTS_MS.browserPrecise,
        "浏览器定位",
      ),
  );
}

export async function readExploreCoordinates(options: {
  amapKey: string;
  getNativeLocation: () => Promise<GeoPoint>;
  getBrowserLocation?: () => Promise<GeoPoint>;
  getPreciseBrowserLocation?: () => Promise<GeoPoint>;
  getAmapLocation?: (amapKey: string) => Promise<GeoPoint>;
  userAgent?: string;
}): Promise<GeoPoint> {
  let lastError: unknown = new Error("定位失败");

  if (shouldTryNativeLocation(options.userAgent)) {
    try {
      const point = await withTimeout(
        options.getNativeLocation(),
        LOCATE_TIMEOUTS_MS.native,
        "系统定位",
      );
      return { ...point, source: point.source ?? "native" };
    } catch (error) {
      lastError = error;
    }
  }

  if (shouldTryBrowserGeolocation(options.userAgent)) {
    try {
      const getBrowser = options.getBrowserLocation ?? getBrowserCoordinates;
      const point = options.getPreciseBrowserLocation
        ? await resolveBrowserCoordinates(getBrowser, options.getPreciseBrowserLocation)
        : await withTimeout(getBrowser(), LOCATE_TIMEOUTS_MS.browser, "浏览器定位");
      return { ...point, source: point.source ?? "browser" };
    } catch (error) {
      lastError = error;
    }
  }

  const amapKey = options.amapKey.trim();
  if (!amapKey) {
    throw lastError instanceof Error ? lastError : new Error(String(lastError));
  }

  try {
    const getAmap = options.getAmapLocation ?? locateAmapCityCoordinates;
    // CitySearch already has its own timeouts (script + plugin + IP city).
    // Wrapping again in 8s would expire during cold start while the JS API is still loading.
    const point = await getAmap(amapKey);
    return { ...point, source: "city" };
  } catch (error) {
    lastError = error;
  }

  throw lastError instanceof Error ? lastError : new Error(String(lastError));
}
