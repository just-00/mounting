export const LOCATE_TIMEOUTS_MS = {
  native: 10_000,
  browserQuick: 2_500,
  browserPrecise: 5_500,
  browser: 8_000,
  js: 8_000,
  ip: 8_000,
  overall: 16_000,
} as const;

export function withTimeout<T>(promise: Promise<T>, ms: number, label: string): Promise<T> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`${label}超时`)), ms);
    promise.then(
      (value) => {
        clearTimeout(timer);
        resolve(value);
      },
      (error) => {
        clearTimeout(timer);
        reject(error);
      },
    );
  });
}

export interface LocateAttempt {
  name: string;
  timeoutMs: number;
  run: () => Promise<string>;
}

export function isMacUnbundledLocateError(error: unknown) {
  const message = String(error);
  return message.includes("开发模式") || message.includes("不会弹出定位权限");
}

export async function runLocateAttempts(
  attempts: LocateAttempt[],
  overallTimeoutMs: number,
): Promise<string> {
  const started = Date.now();
  let lastError: unknown = new Error("定位失败");
  for (const attempt of attempts) {
    const remaining = overallTimeoutMs - (Date.now() - started);
    if (remaining <= 0) {
      break;
    }
    try {
      return await withTimeout(
        attempt.run(),
        Math.min(attempt.timeoutMs, remaining),
        attempt.name,
      );
    } catch (error) {
      lastError = error;
      if (isMacUnbundledLocateError(error)) {
        throw error instanceof Error ? error : new Error(String(error));
      }
    }
  }
  throw lastError instanceof Error ? lastError : new Error(String(lastError));
}

export function shouldTryBrowserGeolocation(userAgent = globalThis.navigator?.userAgent ?? ""): boolean {
  return !/Macintosh|Mac OS X/i.test(userAgent);
}

export function shouldTryNativeLocation(userAgent = globalThis.navigator?.userAgent ?? ""): boolean {
  return /Macintosh|Mac OS X/i.test(userAgent);
}

export function friendlyLocateError(error: unknown) {
  const message = String(error).replace(/^Error:\s*/, "");
  if (message.includes("INVALID_USER_KEY")) {
    return "高德 IP 定位失败: Key 无效。请确认填写的是 Web 服务 Key，并在控制台开通「IP定位」。";
  }
  if (isMacUnbundledLocateError(message)) {
    return message;
  }
  if (message.includes("未获得定位权限") || message.includes("定位服务未开启")) {
    return message;
  }
  if (message.includes("无法根据当前网络识别省份") || message.includes("无法识别当前省份")) {
    return "无法识别当前省份。请关闭 VPN / iCloud 专用代理后重试，或手动勾选省份。";
  }
  return message;
}
