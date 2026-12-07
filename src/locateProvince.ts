import { withTimeout } from "./locateAttempts";

function loadAmapJs(amapKey: string): Promise<void> {
  if (window.AMap) return Promise.resolve();
  return new Promise((resolve, reject) => {
    const existing = document.querySelector<HTMLScriptElement>('script[src*="webapi.amap.com/maps"]');
    if (existing) {
      if (window.AMap) {
        resolve();
        return;
      }
      existing.addEventListener("load", () => resolve(), { once: true });
      existing.addEventListener("error", () => reject(new Error("高德 JS API 加载失败")), { once: true });
      return;
    }
    const script = document.createElement("script");
    script.src = `https://webapi.amap.com/maps?v=2.0&key=${encodeURIComponent(amapKey)}&plugin=AMap.CitySearch`;
    script.onload = () => resolve();
    script.onerror = () => reject(new Error("高德 JS API 加载失败，请确认 Key 已开通 JS API"));
    document.head.appendChild(script);
  });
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

export async function locateRawProvince(amapKey: string): Promise<string> {
  await withTimeout(loadAmapJs(amapKey), 8000, "高德 JS API 加载");
  await withTimeout(plugin("AMap.CitySearch"), 5000, "高德城市定位插件");
  return withTimeout(getLocalCityProvince(), 6000, "高德城市定位");
}

export function getBrowserCoordinates(): Promise<{ longitude: number; latitude: number }> {
  return withTimeout(
    new Promise((resolve, reject) => {
      if (!navigator.geolocation) {
        reject(new Error("浏览器定位不可用"));
        return;
      }
      navigator.geolocation.getCurrentPosition(
        (pos) =>
          resolve({
            longitude: pos.coords.longitude,
            latitude: pos.coords.latitude,
          }),
        (err) => reject(new Error(err.message || "浏览器定位失败")),
        { enableHighAccuracy: false, timeout: 3500, maximumAge: 5 * 60 * 1000 },
      );
    }),
    4000,
    "浏览器定位",
  );
}
