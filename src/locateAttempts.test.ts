import { describe, expect, it } from "vitest";
import {
  friendlyLocateError,
  isMacUnbundledLocateError,
  LOCATE_TIMEOUTS_MS,
  runLocateAttempts,
  shouldTryBrowserGeolocation,
  shouldTryNativeLocation,
  withTimeout,
} from "./locateAttempts";

describe("locate timeouts", () => {
  it("keeps native and overall budgets short enough that 定位中 cannot stick", () => {
    expect(LOCATE_TIMEOUTS_MS.native).toBeLessThanOrEqual(12_000);
    expect(LOCATE_TIMEOUTS_MS.browserQuick).toBeLessThanOrEqual(3_000);
    expect(LOCATE_TIMEOUTS_MS.browserPrecise).toBeLessThanOrEqual(6_000);
    expect(LOCATE_TIMEOUTS_MS.browser).toBeLessThanOrEqual(8_000);
    expect(LOCATE_TIMEOUTS_MS.overall).toBeLessThanOrEqual(20_000);
    expect(LOCATE_TIMEOUTS_MS.overall).toBeGreaterThan(LOCATE_TIMEOUTS_MS.native);
  });

  it("aborts a never-settling attempt instead of hanging", async () => {
    const started = Date.now();
    await expect(
      withTimeout(new Promise(() => {}), 40, "native"),
    ).rejects.toThrow("native超时");
    expect(Date.now() - started).toBeLessThan(400);
  });

  it("moves past a hanging first attempt and uses the next one", async () => {
    const province = await runLocateAttempts(
      [
        { name: "native", timeoutMs: 40, run: () => new Promise(() => {}) },
        { name: "ip", timeoutMs: 40, run: async () => "江苏省" },
      ],
      500,
    );
    expect(province).toBe("江苏省");
  });

  it("fails fast when every attempt hangs", async () => {
    const started = Date.now();
    await expect(
      runLocateAttempts(
        [
          { name: "native", timeoutMs: 30, run: () => new Promise(() => {}) },
          { name: "browser", timeoutMs: 30, run: () => new Promise(() => {}) },
        ],
        80,
      ),
    ).rejects.toThrow(/超时/);
    expect(Date.now() - started).toBeLessThan(400);
  });
});

describe("browser geolocation", () => {
  it("skips WKWebView geolocation on Mac because it never shows a permission prompt", () => {
    expect(shouldTryBrowserGeolocation("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)")).toBe(
      false,
    );
    expect(shouldTryBrowserGeolocation("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")).toBe(true);
  });

  it("only tries native location on Mac", () => {
    expect(shouldTryNativeLocation("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)")).toBe(true);
    expect(shouldTryNativeLocation("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")).toBe(false);
  });
});

describe("friendlyLocateError", () => {
  it("keeps the key-invalid error distinct from a timeout", () => {
    expect(friendlyLocateError("INVALID_USER_KEY")).toContain("Key 无效");
  });

  it("does not fold Mac unbundled errors into the VPN copy", () => {
    const unbundled =
      "当前是开发模式，macOS 不会弹出定位权限。请打开打包后的走山.app，或直接手动勾选省份。";
    expect(isMacUnbundledLocateError(unbundled)).toBe(true);
    expect(friendlyLocateError(unbundled)).toContain("走山.app");
    expect(friendlyLocateError(unbundled)).toContain("打包");
    expect(friendlyLocateError(unbundled)).not.toMatch(/VPN|专用代理/);
  });

  it("keeps IP empty-province errors about the network, not the .app", () => {
    expect(friendlyLocateError("无法识别当前省份")).toContain("VPN");
    expect(friendlyLocateError("无法识别当前省份")).not.toContain("走山.app");
  });
});

describe("unbundled Mac locate", () => {
  it("stops the chain instead of waiting on IP after a tauri-dev binary", async () => {
    await expect(
      runLocateAttempts(
        [
          {
            name: "native",
            timeoutMs: 40,
            run: async () => {
              throw new Error(
                "当前是开发模式，macOS 不会弹出定位权限。请打开打包后的走山.app，或直接手动勾选省份。",
              );
            },
          },
          { name: "ip", timeoutMs: 40, run: async () => "江苏省" },
        ],
        500,
      ),
    ).rejects.toThrow(/走山\.app/);
  });
});
