import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
import { webcrypto } from "node:crypto";
import { fileURLToPath, pathToFileURL } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const LEGACY_COOKIE_FILE = path.join(__dirname, ".cookies.json");
const SITE_ORIGIN = "https://www.2bulu.com";
const HOME_PAGE_URL = `${SITE_ORIGIN}/`;
const USER_AGENT =
  "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/151.0.0.0 Safari/537.36";

let cookieDir = __dirname;
let jsonMode = false;

function getCookieFile() {
  return path.join(cookieDir, "cookies.json");
}

export function setCookieDir(dir) {
  cookieDir = dir;
  fs.mkdirSync(cookieDir, { recursive: true });
}

function log(...args) {
  if (jsonMode) {
    console.error(...args);
  } else {
    console.log(...args);
  }
}

function emitJson(payload) {
  console.log(JSON.stringify(payload));
}

function isBlockedBody(body) {
  return (
    body.includes("safeline") ||
    body.includes("SafeLine") ||
    body.includes("slg-bg") ||
    body.includes("SafeLineChallenge")
  );
}

export function installBrowserMocks(hostname = "localhost") {
  // sign_v1 keeps JS Window objects on the wasm-bindgen heap. Replacing the
  // Window constructor on a later call makes `instanceof Window` fail and the
  // WASM traps with RuntimeError: unreachable — which is what happens after
  // Playwright refreshes cookies and search retries in the same process.
  if (typeof globalThis.Window !== "function") {
    class Window {}
    globalThis.Window = Window;
  }

  const WindowCtor = globalThis.Window;
  const windowObj =
    globalThis.window instanceof WindowCtor ? globalThis.window : new WindowCtor();
  windowObj.location = { hostname };

  globalThis.window = windowObj;
  globalThis.self = windowObj;

  if (!globalThis.crypto?.getRandomValues) {
    globalThis.crypto = webcrypto;
  }
}

export function cookiesToHeader(cookies) {
  return cookies.map((cookie) => `${cookie.name}=${cookie.value}`).join("; ");
}

export function saveCookies(cookies) {
  const file = getCookieFile();
  fs.writeFileSync(file, JSON.stringify(cookies, null, 2), "utf8");
  log("cookies saved:", file);
}

export function loadCookies() {
  const file = getCookieFile();
  if (fs.existsSync(file)) {
    return JSON.parse(fs.readFileSync(file, "utf8"));
  }
  if (cookieDir === __dirname && fs.existsSync(LEGACY_COOKIE_FILE)) {
    return JSON.parse(fs.readFileSync(LEGACY_COOKIE_FILE, "utf8"));
  }
  return null;
}

export function parseCookieHeader(header, domain = "www.2bulu.com") {
  return header
    .split(";")
    .map((part) => {
      const trimmed = part.trim();
      if (!trimmed) return null;
      const eq = trimmed.indexOf("=");
      if (eq <= 0) return null;
      return {
        name: trimmed.slice(0, eq).trim(),
        value: trimmed.slice(eq + 1).trim(),
        domain,
        path: "/",
      };
    })
    .filter(Boolean);
}

export function importCookiesFromHeader(header) {
  const cookies = parseCookieHeader(header);
  const jwtSession = cookies.find((item) => item.name === "sl_jwt_session");
  const jwtSign = cookies.find((item) => item.name === "sl_jwt_sign");
  if (!jwtSession?.value || !jwtSign?.value) {
    throw new Error("cookie string must include sl_jwt_session and sl_jwt_sign");
  }
  saveCookies(cookies);
  return cookies;
}

const PROFILE_DIR = path.join(__dirname, ".chrome-profile");

async function createStealthContext(options = {}) {
  const headless = options.headless ?? process.env.HEADLESS === "1";
  const channel = process.env.BROWSER_CHANNEL || "chrome";

  const { chromium } = await import("patchright");

  const launchOptions = {
    headless,
    channel: channel === "chromium" ? undefined : channel,
    locale: "zh-CN",
    timezoneId: "Asia/Shanghai",
    viewport: null,
    args: [
      "--disable-blink-features=AutomationControlled",
      "--no-first-run",
      "--no-default-browser-check",
      "--disable-infobars",
    ],
    ignoreDefaultArgs: ["--enable-automation"],
  };

  fs.mkdirSync(PROFILE_DIR, { recursive: true });
  const context = await chromium.launchPersistentContext(PROFILE_DIR, launchOptions);
  log("using patchright + persistent profile:", PROFILE_DIR);
  if (channel !== "chromium") {
    log("using browser channel:", channel);
  }

  await context.addInitScript(() => {
    for (const key of Object.keys(window)) {
      if (/^__(playwright|pw|driver|selenium|webdriver)/i.test(key)) {
        try {
          delete window[key];
        } catch {}
      }
    }

    Object.defineProperty(navigator, "webdriver", {
      get: () => false,
    });

    Object.defineProperty(navigator, "languages", {
      get: () => ["zh-CN", "zh", "en"],
    });
  });

  return { context, persistent: true };
}

function isNotFoundPage(url, title, text) {
  const hay = `${title}\n${text}`;
  if (/404|页面不存在|找不到页面|Not Found/i.test(hay)) return true;
  try {
    return /404/i.test(new URL(url).pathname);
  } catch {
    return false;
  }
}

async function readPageState(page) {
  const text = await page.locator("body").innerText().catch(() => "");
  const html = await page.content().catch(() => "");
  const title = await page.title().catch(() => "");
  const url = page.url();

  const safelineBlock =
    html.includes('id="slg-title"') ||
    html.includes("/.safeline/static/favicon.png");
  const notFound = isNotFoundPage(url, title, text);
  const blocked =
    text.includes("当前环境正在被调试") ||
    text.includes("客户端异常") ||
    safelineBlock ||
    notFound;

  return {
    text,
    html,
    title,
    debugging: text.includes("当前环境正在被调试"),
    clientError: text.includes("客户端异常") || notFound,
    safelineBlock,
    notFound,
    siteReady: url.includes("2bulu.com") && !blocked,
  };
}

async function assertNotDebugPage(page) {
  const { debugging } = await readPageState(page);
  if (debugging) {
    throw new Error(
      "2bulu still detected automation (当前环境正在被调试). Try cookies-cdp or cookies-import."
    );
  }
}

export async function fetchCookiesViaCdp(port = Number(process.env.CDP_PORT || 9222)) {
  const { chromium } = await import("playwright");
  const browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
  const context = browser.contexts()[0];
  if (!context) {
    throw new Error(`no browser context on CDP port ${port}`);
  }

  const cookies = await context.cookies("https://www.2bulu.com");
  const jwtSession = cookies.find((item) => item.name === "sl_jwt_session");
  const jwtSign = cookies.find((item) => item.name === "sl_jwt_sign");
  if (!jwtSession?.value || !jwtSign?.value) {
    throw new Error(
      "sl_jwt_session / sl_jwt_sign not found; open https://www.2bulu.com/ in the debug Chrome window first"
    );
  }

  saveCookies(cookies);
  await browser.close();
  return cookies;
}

export async function fetchCookiesFromBrowser(options = {}) {
  const {
    url = HOME_PAGE_URL,
    timeoutMs = 180_000,
    headless = process.env.HEADLESS === "1",
  } = options;

  if (headless) {
    log("HEADLESS=1: safeline challenge often fails headless; unset HEADLESS for visible browser");
  }

  const { context } = await createStealthContext({ headless });
  const page = context.pages()[0] ?? (await context.newPage());

  log("opening browser:", url);
  log(headless ? "headless mode" : "visible browser window (wait for challenge if shown)");

  try {
    await page.goto(url, {
      waitUntil: "domcontentloaded",
      timeout: timeoutMs,
    });

    const cookies = await waitForReadySession(context, page, timeoutMs);
    log("got ready session with sl_jwt cookies");
    markCookiesRefreshedByBrowser();
    return cookies;
  } finally {
    await context.close();
  }
}

export async function ensureCookies({ refresh = false, fetchIfMissing = true } = {}) {
  if (!refresh) {
    const cached = loadCookies();
    if (cached?.length) {
      const { ready } = pickJwtCookies(cached);
      if (ready) {
        log("using cached cookies:", getCookieFile());
        return cached;
      }
    }
  }

  if (!fetchIfMissing && !refresh) {
    throw new Error(
      "两步路会话未配置，请先导入 Cookie（需包含 sl_jwt_session 和 sl_jwt_sign）"
    );
  }

  return fetchCookiesFromBrowser();
}

export function mergeResponseCookies(cookies, response, domain = "www.2bulu.com") {
  const getSetCookie = response.headers.getSetCookie?.bind(response.headers);
  const setCookies = getSetCookie ? getSetCookie() : [];

  if (!setCookies.length) {
    return cookies;
  }

  const map = new Map(cookies.map((cookie) => [cookie.name, { ...cookie }]));

  for (const line of setCookies) {
    const parts = line.split(";").map((part) => part.trim());
    const [nameValue, ...attrs] = parts;
    const eq = nameValue.indexOf("=");
    if (eq <= 0) continue;

    const name = nameValue.slice(0, eq).trim();
    const value = nameValue.slice(eq + 1).trim();
    const current = map.get(name) ?? { domain, path: "/" };
    const next = { ...current, name, value, domain, path: current.path || "/" };

    for (const attr of attrs) {
      const lower = attr.toLowerCase();
      if (lower.startsWith("max-age=")) {
        const maxAge = Number(attr.slice(8));
        if (!Number.isNaN(maxAge)) {
          next.expires = Date.now() / 1000 + maxAge;
        }
      } else if (lower.startsWith("expires=")) {
        const expires = Date.parse(attr.slice(8));
        if (!Number.isNaN(expires)) {
          next.expires = expires / 1000;
        }
      } else if (lower === "httponly") {
        next.httpOnly = true;
      } else if (lower === "secure") {
        next.secure = true;
      }
    }

    map.set(name, next);
  }

  return [...map.values()];
}

function pickJwtCookies(cookies) {
  const jwtSession = cookies.find((item) => item.name === "sl_jwt_session");
  const jwtSign = cookies.find((item) => item.name === "sl_jwt_sign");
  return { jwtSession, jwtSign, ready: Boolean(jwtSession?.value && jwtSign?.value) };
}

async function waitForReadySession(context, page, timeoutMs = 180_000) {
  const deadline = Date.now() + timeoutMs;
  let lastLog = "";
  let staleJwtTicks = 0;

  while (Date.now() < deadline) {
    await assertNotDebugPage(page);

    const state = await readPageState(page);
    const cookies = await context.cookies("https://www.2bulu.com");
    const { ready: hasJwt } = pickJwtCookies(cookies);

    if (state.siteReady && hasJwt) {
      log("session ready: 2bulu home loaded and jwt cookies present");
      saveCookies(cookies);
      return cookies;
    }

    if (hasJwt && !state.siteReady && (state.clientError || state.safelineBlock)) {
      staleJwtTicks += 1;
      if (staleJwtTicks >= 3) {
        log("stale jwt cookies with challenge/404 page, reloading home...");
        await page.goto(HOME_PAGE_URL, {
          waitUntil: "domcontentloaded",
          timeout: 60_000,
        });
        staleJwtTicks = 0;
      }
    } else {
      staleJwtTicks = 0;
    }

    let message = "waiting";
    if (state.notFound) {
      message = "got 404, switching to 2bulu home...";
      await page.goto(HOME_PAGE_URL, {
        waitUntil: "domcontentloaded",
        timeout: 60_000,
      });
    } else if (state.clientError || state.safelineBlock) {
      message = "safeline challenge in progress, please wait...";
    } else if (hasJwt && !state.siteReady) {
      message = "jwt cookies found but 2bulu home not ready yet...";
    } else if (state.siteReady && !hasJwt) {
      message = "2bulu home ready, waiting for jwt cookies...";
    } else {
      message = "loading 2bulu home...";
    }

    if (message !== lastLog) {
      log(message);
      lastLog = message;
    }

    await page.waitForTimeout(2000);
  }

  throw new Error(
    "timeout waiting for ready session; complete the safeline challenge in the browser window"
  );
}

export async function searchTrackViaBrowser(params, result, existingContext = null) {
  const signHeaders = {
    "x-web-cnonce": result.cnonce,
    "x-web-signature": result.signature,
    "x-web-timestamp": result.timestamp,
  };
  log("sign headers:", signHeaders);

  const ownsContext = !existingContext;
  const headless = process.env.HEADLESS === "1";
  const context = existingContext ?? (await createStealthContext({ headless })).context;

  try {
    const page = context.pages()[0] ?? (await context.newPage());

    log("warming up session:", HOME_PAGE_URL);
    await page.goto(HOME_PAGE_URL, {
      waitUntil: "domcontentloaded",
      timeout: 60_000,
    });

    await waitForReadySession(context, page, 180_000);
    await page.waitForTimeout(1000);

    const response = await page.evaluate(
      async ({ body, headers }) => {
        const res = await fetch("/track/track_search_result.htm", {
          method: "POST",
          headers: {
            Accept: "application/json, text/plain, */*",
            "Content-Type": "application/json",
            "X-Requested-With": "XMLHttpRequest",
            "x-captcha-verify-param": "",
            "x-scene-id": "",
            ...headers,
          },
          body,
          credentials: "include",
        });
        return {
          status: res.status,
          statusText: res.statusText,
          body: await res.text(),
        };
      },
      { body: params, headers: signHeaders }
    );

    const cookies = await context.cookies("https://www.2bulu.com");
    if (response.status === 200) {
      saveCookies(cookies);
    } else {
      log("search failed, cookies not overwritten");
    }

    log("status:", response.status, response.statusText);
    log(
      "body:",
      response.body.slice(0, 500) + (response.body.length > 500 ? "..." : "")
    );
    return { status: response.status, body: response.body, cookies, context: ownsContext ? null : context };
  } finally {
    if (ownsContext) {
      await context.close();
    }
  }
}

export async function searchTrack(params, result, cookies) {
  const signHeaders = {
    "x-web-cnonce": result.cnonce,
    "x-web-signature": result.signature,
    "x-web-timestamp": result.timestamp,
  };

  const cookieHeader = cookiesToHeader(cookies);
  log("sign headers:", signHeaders);

  const res = await fetch("https://www.2bulu.com/track/track_search_result.htm", {
    method: "POST",
    headers: {
      Accept: "application/json, text/plain, */*",
      "Accept-Language": "zh-CN,zh;q=0.9,ja;q=0.8",
      "Cache-Control": "no-cache",
      Connection: "keep-alive",
      "Content-Type": "application/json",
      Cookie: cookieHeader,
      Origin: "https://www.2bulu.com",
      Pragma: "no-cache",
      Referer: "https://www.2bulu.com/track/search-%E8%A5%BF%E6%B9%96.htm",
      "Sec-Fetch-Dest": "empty",
      "Sec-Fetch-Mode": "cors",
      "Sec-Fetch-Site": "same-origin",
      "User-Agent": USER_AGENT,
      "X-Requested-With": "XMLHttpRequest",
      "sec-ch-ua":
        '"Not=A?Brand";v="99", "Google Chrome";v="151", "Chromium";v="151"',
      "sec-ch-ua-mobile": "?0",
      "sec-ch-ua-platform": '"Windows"',
      "x-captcha-verify-param": "",
      "x-scene-id": "",
      ...signHeaders,
    },
    body: params,
  });

  const text = await res.text();
  const setCookies = res.headers.getSetCookie?.() ?? [];
  const nextCookies = mergeResponseCookies(cookies, res);
  if (setCookies.length) {
    saveCookies(nextCookies);
    log(
      "cookies refreshed from Set-Cookie:",
      setCookies.map((line) => line.split(";")[0]).join(", ")
    );
  }

  log("status:", res.status, res.statusText);
  if (!jsonMode) {
    log("body:", text.slice(0, 500) + (text.length > 500 ? "..." : ""));
  }
  return { status: res.status, body: text, cookies: nextCookies };
}

function searchSessionPath(keyword) {
  const hash = crypto.createHash("sha256").update(keyword).digest("hex").slice(0, 16);
  return path.join(cookieDir, "search-sessions", `${hash}.json`);
}

function loadSearchSession(keyword) {
  const file = searchSessionPath(keyword);
  if (!fs.existsSync(file)) {
    return null;
  }
  try {
    const session = JSON.parse(fs.readFileSync(file, "utf8"));
    if (session?.keyword !== keyword || !session?.firstFindPageTime) {
      return null;
    }
    return session;
  } catch {
    return null;
  }
}

function saveSearchSession(keyword, firstFindPageTime) {
  const file = searchSessionPath(keyword);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(
    file,
    JSON.stringify(
      {
        keyword,
        firstFindPageTime: String(firstFindPageTime),
        createdAt: new Date().toISOString(),
      },
      null,
      2,
    ),
    "utf8",
  );
}

function clearSearchSession(keyword) {
  const file = searchSessionPath(keyword);
  if (fs.existsSync(file)) {
    fs.unlinkSync(file);
  }
}

function isLoginRequiredBody(body) {
  return body.includes("请先登录");
}

function normalizeSortType(value) {
  return value === "2" ? "2" : "0";
}

async function runSignTest(keyword = "西湖", page = 1, firstFindPageTime = "", hostname = "localhost", sortType = "0") {
  installBrowserMocks(hostname);

  const { initSync, sign_v1 } = await import("./sign.js");
  const wasmBytes = fs.readFileSync(path.join(__dirname, "sign_V1_bin.wasm"));
  initSync({ module: wasmBytes });

  const params = JSON.stringify({
    key: keyword,
    pageNumber: String(page),
    sortType: normalizeSortType(sortType),
    minMileage: "",
    maxMileage: "",
    trackType: "",
    firstFindPageTime: page === 1 ? "" : String(firstFindPageTime),
    areaId: "",
    parentId: "",
  });

  let result;
  try {
    result = sign_v1(params);
  } catch (err) {
    throw new Error(formatSidecarError(err));
  }
  if (typeof result === "string") {
    result = JSON.parse(result);
  }
  log("input:", params);
  log("sign_v1 result:", result);
  return { params, result };
}

function formatSidecarError(err) {
  const message = String(err?.message || err);
  if (err?.name === "RuntimeError" || /unreachable/i.test(message)) {
    return "两步路签名失败，请重试搜索";
  }
  return message;
}

function parsePagination(html, fallbackPage = 1) {
  if (isLoginRequiredBody(html)) {
    return {
      page: fallbackPage,
      total_pages: fallbackPage,
      has_next: false,
      has_prev: fallbackPage > 1,
    };
  }

  const currentMatch = html.match(/<span class="current">(\d+)<\/span>/);
  const page = currentMatch ? Number(currentMatch[1]) : fallbackPage;
  const totalPageMatch = html.match(/name="totalPage"\s+value="(\d+)"/);
  const totalFromHidden = totalPageMatch ? Number(totalPageMatch[1]) : 0;
  const pageNumbers = [...html.matchAll(/searchTrackList\((\d+)\)/g)]
    .map((match) => Number(match[1]))
    .filter((num) => Number.isFinite(num) && num > 0);
  const totalPages = totalFromHidden || (pageNumbers.length ? Math.max(...pageNumbers, page) : page);
  const hasNext = /<a[^>]+onclick="searchTrackList\(\d+\);"\s*>\s*下一页\s*<\/a>/.test(html);
  const hasPrev = /<a[^>]+onclick="searchTrackList\(\d+\);"\s*>\s*上一页\s*<\/a>/.test(html);
  return { page, total_pages: totalPages, has_next: hasNext, has_prev: hasPrev };
}

function isSessionExpired(status, body) {
  return status === 401 || status === 403 || status === 419 || status === 468 || isBlockedBody(body);
}

function cookieRefreshLockPath() {
  return path.join(cookieDir, ".refresh.lock");
}

function browserRefreshStampPath() {
  return path.join(cookieDir, ".browser-refreshed");
}

function markCookiesRefreshedByBrowser() {
  fs.writeFileSync(browserRefreshStampPath(), String(Date.now()), "utf8");
}

function cookiesFreshlyRefreshed(maxAgeMs = 20_000) {
  try {
    const stamped = Number(fs.readFileSync(browserRefreshStampPath(), "utf8"));
    if (!Number.isFinite(stamped) || Date.now() - stamped > maxAgeMs) return null;
  } catch {
    return null;
  }
  const cached = loadCookies();
  if (!cached?.length || !pickJwtCookies(cached).ready) return null;
  return cached;
}

async function acquireCookieRefreshLock(timeoutMs = 180_000) {
  const file = cookieRefreshLockPath();
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    try {
      fs.writeFileSync(file, `${process.pid}\n${Date.now()}`, { flag: "wx" });
      return true;
    } catch {
      try {
        const age = Date.now() - fs.statSync(file).mtimeMs;
        if (age > timeoutMs) {
          fs.unlinkSync(file);
          continue;
        }
      } catch {
        continue;
      }
      const fresh = cookiesFreshlyRefreshed();
      if (fresh) {
        log("cookies were refreshed by another process");
        return false;
      }
      log("another process is refreshing cookies, waiting...");
      await new Promise((resolve) => setTimeout(resolve, 1000));
    }
  }
  return false;
}

function releaseCookieRefreshLock() {
  const file = cookieRefreshLockPath();
  try {
    const owner = fs.readFileSync(file, "utf8").split("\n")[0]?.trim();
    if (!owner || owner === String(process.pid)) {
      fs.unlinkSync(file);
    }
  } catch {}
}

async function refreshCookiesViaBrowser() {
  const acquired = await acquireCookieRefreshLock();
  try {
    const fresh = cookiesFreshlyRefreshed();
    if (fresh) return fresh;
    if (!acquired) {
      const cached = loadCookies();
      if (cached?.length && pickJwtCookies(cached).ready) {
        log("using cookies after waiting for another refresh");
        return cached;
      }
    }
    return await fetchCookiesFromBrowser();
  } finally {
    if (acquired) releaseCookieRefreshLock();
  }
}

function absoluteTrackUrl(url) {
  const trimmed = String(url ?? "").trim();
  if (!trimmed) {
    throw new Error("缺少轨迹详情链接");
  }
  if (/^https?:\/\//i.test(trimmed)) {
    return trimmed;
  }
  if (trimmed.startsWith("/")) {
    return `https://www.2bulu.com${trimmed}`;
  }
  return `https://www.2bulu.com/track/${trimmed.replace(/^track\//, "")}`;
}

async function withSessionCookies(options, requestFn) {
  const refreshCookies = options.refreshCookies ?? false;
  const autoRefreshCookies = options.autoRefreshCookies ?? true;

  let cookiesRefreshed = refreshCookies;
  let cookies;
  try {
    cookies = await ensureCookies({
      refresh: refreshCookies,
      fetchIfMissing: refreshCookies || autoRefreshCookies,
    });
  } catch (err) {
    if (!autoRefreshCookies) throw err;
    log("cookie unavailable, opening browser:", err.message);
    cookies = await refreshCookiesViaBrowser();
    cookiesRefreshed = true;
  }

  let response = await requestFn(cookies);
  if (isSessionExpired(response.status, response.body)) {
    if (!autoRefreshCookies && !refreshCookies) {
      throw new Error("两步路会话已过期，请重新导入 Cookie");
    }
    log("session expired, refreshing cookies via browser...");
    cookies = await refreshCookiesViaBrowser();
    cookiesRefreshed = true;
    log("retrying request with refreshed cookies...");
    response = await requestFn(cookies);
    if (isSessionExpired(response.status, response.body)) {
      throw new Error("两步路会话刷新后仍失败，请在弹出的浏览器窗口完成验证后重试");
    }
  }

  return { ...response, cookies_refreshed: cookiesRefreshed };
}

export async function fetchTrackPage(url, cookies) {
  const cookieHeader = cookiesToHeader(cookies);
  const res = await fetch(url, {
    method: "GET",
    headers: {
      Accept:
        "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,image/apng,*/*;q=0.8,application/signed-exchange;v=b3;q=0.7",
      "Accept-Language": "zh-CN,zh;q=0.9,ja;q=0.8",
      "Cache-Control": "no-cache",
      Connection: "keep-alive",
      Cookie: cookieHeader,
      Pragma: "no-cache",
      Referer: HOME_PAGE_URL,
      "Sec-Fetch-Dest": "document",
      "Sec-Fetch-Mode": "navigate",
      "Sec-Fetch-Site": "same-origin",
      "Sec-Fetch-User": "?1",
      "Upgrade-Insecure-Requests": "1",
      "User-Agent": USER_AGENT,
      "sec-ch-ua":
        '"Not=A?Brand";v="99", "Google Chrome";v="151", "Chromium";v="151"',
      "sec-ch-ua-mobile": "?0",
      "sec-ch-ua-platform": '"Windows"',
    },
  });

  const text = await res.text();
  const setCookies = res.headers.getSetCookie?.() ?? [];
  const nextCookies = mergeResponseCookies(cookies, res);
  if (setCookies.length) {
    saveCookies(nextCookies);
    log(
      "cookies refreshed from Set-Cookie:",
      setCookies.map((line) => line.split(";")[0]).join(", "),
    );
  }

  log("detail status:", res.status, res.statusText);
  if (!jsonMode) {
    log("body:", text.slice(0, 500) + (text.length > 500 ? "..." : ""));
  }
  return { status: res.status, body: text, cookies: nextCookies };
}

export async function runDetailFlow(url, options = {}) {
  const target = absoluteTrackUrl(url);
  const response = await withSessionCookies(options, (cookies) => fetchTrackPage(target, cookies));

  if (response.status !== 200) {
    throw new Error(`两步路详情失败: HTTP ${response.status}`);
  }
  if (isLoginRequiredBody(response.body)) {
    throw new Error("两步路详情需要登录，请重新导入 Cookie");
  }

  if (options.json) {
    emitJson({
      ok: true,
      status: response.status,
      body: response.body,
      cookies_refreshed: response.cookies_refreshed,
    });
  }

  return response;
}

export async function runSearchFlow(keyword = "西湖", options = {}) {
  const page = options.page ?? 1;
  const resetSession = options.resetSession ?? false;
  const sortType = normalizeSortType(options.sortType);

  if (resetSession || page === 1) {
    clearSearchSession(keyword);
  }

  let session = page > 1 ? loadSearchSession(keyword) : null;
  if (page > 1 && !session) {
    log("search session missing for page > 1, warming up page 1...");
    await runSearchFlow(keyword, {
      ...options,
      page: 1,
      resetSession: true,
    });
    session = loadSearchSession(keyword);
    if (!session) {
      throw new Error("两步路分页会话建立失败，请从第一页重新搜索");
    }
  }

  const firstFindPageTime =
    page === 1 ? String(Date.now()) : session?.firstFindPageTime ?? "";

  async function searchOnce(cookies) {
    const { params, result } = await runSignTest(
      keyword,
      page,
      page === 1 ? "" : firstFindPageTime,
      "localhost",
      sortType,
    );
    return searchTrack(params, result, cookies);
  }

  const response = await withSessionCookies(options, searchOnce);

  if (response.status !== 200) {
    throw new Error(`两步路搜索失败: HTTP ${response.status}`);
  }

  if (isLoginRequiredBody(response.body)) {
    if (page > 1) {
      clearSearchSession(keyword);
    }
    throw new Error("两步路分页会话无效，请从第一页重新搜索");
  }

  if (page === 1) {
    saveSearchSession(keyword, firstFindPageTime);
  }

  const pagination = parsePagination(response.body, page);

  if (options.json) {
    emitJson({
      ok: true,
      status: response.status,
      body: response.body,
      pagination,
      cookies_refreshed: response.cookies_refreshed,
    });
  }

  return { ...response, pagination };
}

function parseArgv(argv) {
  const positional = [];
  let refreshCookies = false;
  let useJson = false;
  let cookiesDir = null;
  let page = 1;
  let autoRefreshCookies = true;
  let resetSession = false;
  let sortType = "0";

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--json") {
      useJson = true;
    } else if (arg === "--refresh-cookies") {
      refreshCookies = true;
    } else if (arg === "--reset-session") {
      resetSession = true;
    } else if (arg === "--no-auto-refresh") {
      autoRefreshCookies = false;
    } else if (arg === "--auto-refresh-cookies") {
      autoRefreshCookies = true;
    } else if (arg === "--cookies-dir") {
      cookiesDir = argv[i + 1];
      if (!cookiesDir) {
        throw new Error("--cookies-dir requires a path");
      }
      i += 1;
    } else if (arg === "--page") {
      page = Number(argv[i + 1]);
      if (!Number.isFinite(page) || page < 1) {
        throw new Error("--page requires a positive number");
      }
      i += 1;
    } else if (arg === "--sort-type") {
      sortType = argv[i + 1];
      if (sortType == null) {
        throw new Error("--sort-type requires a value");
      }
      i += 1;
    } else {
      positional.push(arg);
    }
  }

  if (cookiesDir) {
    setCookieDir(path.resolve(cookiesDir));
  }

  return { positional, refreshCookies, useJson, page, autoRefreshCookies, resetSession, sortType };
}

function formatCookieSummary(cookies) {
  return cookies
    .filter((item) => item.name.startsWith("sl_") || item.name === "SESSION")
    .map((item) => `${item.name}=${item.value}`)
    .join("\n");
}

async function main() {
  const { positional, refreshCookies, useJson, page, autoRefreshCookies, resetSession, sortType } = parseArgv(
    process.argv.slice(2),
  );
  jsonMode = useJson;
  const command = positional[0];

  if (command === "cookies") {
    const cookies = await fetchCookiesFromBrowser();
    if (useJson) {
      emitJson({ ok: true, cookies });
      return;
    }
    console.log(formatCookieSummary(cookies));
    return;
  }

  if (command === "cookies-import") {
    const header = positional[1];
    if (!header) {
      throw new Error('usage: node sign/run.mjs cookies-import [--cookies-dir DIR] "<cookie header>"');
    }
    const cookies = importCookiesFromHeader(header);
    if (useJson) {
      emitJson({ ok: true, cookies });
      return;
    }
    console.log(formatCookieSummary(cookies));
    return;
  }

  if (command === "cookies-cdp") {
    const cookies = await fetchCookiesViaCdp();
    if (useJson) {
      emitJson({ ok: true, cookies });
      return;
    }
    console.log(formatCookieSummary(cookies));
    return;
  }

  if (command === "search") {
    const keyword = positional[1] ?? "西湖";
    await runSearchFlow(keyword, {
      refreshCookies,
      json: useJson,
      page,
      autoRefreshCookies,
      resetSession,
      sortType,
    });
    return;
  }

  if (command === "detail") {
    const url = positional[1];
    if (!url) {
      throw new Error("usage: node sign/run.mjs detail [--json] [--cookies-dir DIR] <track-url>");
    }
    await runDetailFlow(url, {
      refreshCookies,
      json: useJson,
      autoRefreshCookies,
    });
    return;
  }

  if (command === "search-browser") {
    const keyword = positional[1] ?? "西湖";
    const { params, result } = await runSignTest(keyword, 1, "");
    await searchTrackViaBrowser(params, result);
    return;
  }

  await runSignTest(positional[0] ?? "西湖", 1, "");
}

const isCli = process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href;
if (isCli) {
  main().catch((err) => {
    const message = formatSidecarError(err);
    if (jsonMode) {
      emitJson({ ok: false, error: message });
    } else {
      console.error(message);
      if (err?.stack && message !== String(err?.message || err)) {
        console.error(err);
      }
    }
    process.exit(1);
  });
}
