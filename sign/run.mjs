import fs from "node:fs";
import path from "node:path";
import { webcrypto } from "node:crypto";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const COOKIE_FILE = path.join(__dirname, ".cookies.json");
const SEARCH_PAGE_URL = "https://www.2bulu.com/track/search.htm";
const USER_AGENT =
  "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/151.0.0.0 Safari/537.36";

function installBrowserMocks(hostname = "localhost") {
  class Window {}

  const windowObj = new Window();
  windowObj.location = { hostname };

  globalThis.Window = Window;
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
  fs.writeFileSync(COOKIE_FILE, JSON.stringify(cookies, null, 2), "utf8");
  console.log("cookies saved:", COOKIE_FILE);
}

export function loadCookies() {
  if (!fs.existsSync(COOKIE_FILE)) {
    return null;
  }
  return JSON.parse(fs.readFileSync(COOKIE_FILE, "utf8"));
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
  console.log("using patchright + persistent profile:", PROFILE_DIR);
  if (channel !== "chromium") {
    console.log("using browser channel:", channel);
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

async function readPageState(page) {
  const text = await page.locator("body").innerText().catch(() => "");
  const html = await page.content().catch(() => "");
  const title = await page.title().catch(() => "");

  const safelineBlock =
    html.includes('id="slg-title"') ||
    html.includes("/.safeline/static/favicon.png");

  return {
    text,
    html,
    title,
    debugging: text.includes("当前环境正在被调试"),
    clientError: text.includes("客户端异常"),
    safelineBlock,
    searchReady:
      page.url().includes("/track/search") &&
      !text.includes("当前环境正在被调试") &&
      !text.includes("客户端异常") &&
      !safelineBlock,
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
      "sl_jwt_session / sl_jwt_sign not found; open https://www.2bulu.com/track/search.htm in the debug Chrome window first"
    );
  }

  saveCookies(cookies);
  await browser.close();
  return cookies;
}

export async function fetchCookiesFromBrowser(options = {}) {
  const {
    url = SEARCH_PAGE_URL,
    timeoutMs = 180_000,
    headless = process.env.HEADLESS === "1",
  } = options;

  if (headless) {
    console.warn("HEADLESS=1: safeline challenge often fails headless; unset HEADLESS for visible browser");
  }

  const { context } = await createStealthContext({ headless });
  const page = context.pages()[0] ?? (await context.newPage());

  console.log("opening browser:", url);
  console.log(headless ? "headless mode" : "visible browser window (wait for challenge if shown)");

  try {
    await page.goto(url, {
      waitUntil: "domcontentloaded",
      timeout: timeoutMs,
    });

    const cookies = await waitForReadySession(context, page, timeoutMs);
    console.log("got ready session with sl_jwt cookies");
    return cookies;
  } finally {
    await context.close();
  }
}

export async function ensureCookies({ refresh = false } = {}) {
  if (!refresh) {
    const cached = loadCookies();
    if (cached?.length) {
      const jwtSession = cached.find((item) => item.name === "sl_jwt_session");
      const jwtSign = cached.find((item) => item.name === "sl_jwt_sign");
      if (jwtSession?.value && jwtSign?.value) {
        console.log("using cached cookies:", COOKIE_FILE);
        return cached;
      }
    }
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

    if (state.searchReady && hasJwt) {
      console.log("session ready: search page loaded and jwt cookies present");
      saveCookies(cookies);
      return cookies;
    }

    if (hasJwt && !state.searchReady && (state.clientError || state.safelineBlock)) {
      staleJwtTicks += 1;
      if (staleJwtTicks >= 3) {
        console.log("stale jwt cookies with challenge page, reloading...");
        await page.goto(SEARCH_PAGE_URL, {
          waitUntil: "domcontentloaded",
          timeout: 60_000,
        });
        staleJwtTicks = 0;
      }
    } else {
      staleJwtTicks = 0;
    }

    let message = "waiting";
    if (state.clientError || state.safelineBlock) {
      message = "safeline challenge in progress, please wait...";
    } else if (hasJwt && !state.searchReady) {
      message = "jwt cookies found but search page not ready yet...";
    } else if (state.searchReady && !hasJwt) {
      message = "search page ready, waiting for jwt cookies...";
    } else {
      message = "loading search page...";
    }

    if (message !== lastLog) {
      console.log(message);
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
  console.log("sign headers:", signHeaders);

  const ownsContext = !existingContext;
  const headless = process.env.HEADLESS === "1";
  const context = existingContext ?? (await createStealthContext({ headless })).context;

  try {
    const page = context.pages()[0] ?? (await context.newPage());

    console.log("warming up session:", SEARCH_PAGE_URL);
    await page.goto(SEARCH_PAGE_URL, {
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
      console.log("search failed, cookies not overwritten");
    }

    console.log("status:", response.status, response.statusText);
    console.log(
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
  console.log("sign headers:", signHeaders);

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
    console.log(
      "cookies refreshed from Set-Cookie:",
      setCookies.map((line) => line.split(";")[0]).join(", ")
    );
  }

  console.log("status:", res.status, res.statusText);
  console.log("body:", text.slice(0, 500) + (text.length > 500 ? "..." : ""));
  return { status: res.status, body: text, cookies: nextCookies };
}

async function runSignTest(keyword = "西湖", hostname = "localhost") {
  installBrowserMocks(hostname);

  const { initSync, sign_v1 } = await import("./sign.js");
  const wasmBytes = fs.readFileSync(path.join(__dirname, "sign_V1_bin.wasm"));
  initSync({ module: wasmBytes });

  const params = JSON.stringify({
    key: keyword,
    pageNumber: "1",
    sortType: "0",
    minMileage: "",
    maxMileage: "",
    trackType: "",
    firstFindPageTime: "",
    areaId: "",
    parentId: "",
  });

  const result = sign_v1(params);
  console.log("input:", params);
  console.log("sign_v1 result:", result);
  return { params, result };
}

async function runSearchFlow(keyword = "西湖", refreshCookies = false) {
  const { params, result } = await runSignTest(keyword, "localhost");
  if (refreshCookies) {
    console.log("search will refresh cookies in browser session");
  }
  return searchTrackViaBrowser(params, result);
}

async function main() {
  const command = process.argv[2];

  if (command === "cookies") {
    const cookies = await fetchCookiesFromBrowser();
    console.log(
      cookies
        .filter((item) => item.name.startsWith("sl_") || item.name === "SESSION")
        .map((item) => `${item.name}=${item.value}`)
        .join("\n")
    );
    return;
  }

  if (command === "cookies-import") {
    const header = process.argv[3];
    if (!header) {
      console.error('usage: node sign/run.mjs cookies-import "<cookie header>"');
      process.exit(1);
    }
    const cookies = importCookiesFromHeader(header);
    console.log(
      cookies
        .filter((item) => item.name.startsWith("sl_") || item.name === "SESSION")
        .map((item) => `${item.name}=${item.value}`)
        .join("\n")
    );
    return;
  }

  if (command === "cookies-cdp") {
    const cookies = await fetchCookiesViaCdp();
    console.log(
      cookies
        .filter((item) => item.name.startsWith("sl_") || item.name === "SESSION")
        .map((item) => `${item.name}=${item.value}`)
        .join("\n")
    );
    return;
  }

  if (command === "search") {
    const keyword = process.argv[3] ?? "西湖";
    const refreshCookies = process.argv.includes("--refresh-cookies");
    await runSearchFlow(keyword, refreshCookies);
    return;
  }

  await runSignTest(process.argv[2] ?? "西湖");
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
