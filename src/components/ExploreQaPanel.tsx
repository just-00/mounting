import { useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "../api";
import {
  buildUserPrompt,
  clipHistory,
  compactAssistantHistory,
  pickCatalogPois,
  QA_SYSTEM_PROMPT,
  type ChatTurn,
} from "../exploreQa/prompt";
import { parseQaLlmContent } from "../exploreQa/parse";
import { nextItemRevealDelay, startRevealText } from "../exploreQa/reveal";
import type { AmapStatus, LlmStatus, NormalizedRoute, PoiRecord } from "../types";
import { CacheOnlyHint, LLM_CHECKING_HINT, qaCacheOnlyHint } from "./CacheOnlyHint";
import { ExplorePoiItem } from "./ExplorePoiItem";
import { RouteCard } from "./RouteCard";

type PanelItem =
  | { kind: "spot"; poi: PoiRecord; reason: string }
  | { kind: "route"; route: NormalizedRoute; reason: string };

function sameQaItem(left: PanelItem, right: PanelItem) {
  if (left.kind === "spot" && right.kind === "spot") {
    return left.poi.poi_id === right.poi.poi_id;
  }
  if (left.kind === "route" && right.kind === "route") {
    return left.route.id === right.route.id;
  }
  return false;
}

type UiMessage = {
  id: string;
  role: "user" | "assistant";
  text: string;
  items: PanelItem[];
  itemRevealCount?: number;
  revealDone?: boolean;
  progress?: string;
  error?: string;
};

interface QaProgressPayload {
  requestId: string;
  message: string;
}

interface QaItemPayload {
  requestId: string;
  kind: string;
  reason: string;
  poi?: PoiRecord | null;
  route?: NormalizedRoute | null;
}

interface QaDonePayload {
  requestId: string;
  names: string[];
  emptyHint?: string | null;
}

interface Props {
  hasKey: boolean;
  amapKey: string;
  amapStatus: AmapStatus;
  llmStatus: LlmStatus;
  provinceName: string;
  cityName: string;
  cityCode: string;
  districtName: string;
  streetName: string;
  selectedPoi: PoiRecord | null;
  catalogPois: PoiRecord[];
  onFocusPoi: (poi: PoiRecord) => void;
}

export function ExploreQaPanel({
  hasKey,
  amapKey,
  amapStatus,
  llmStatus,
  provinceName,
  cityName,
  cityCode,
  districtName,
  streetName,
  selectedPoi,
  catalogPois,
  onFocusPoi,
}: Props) {
  const [input, setInput] = useState("");
  const [messages, setMessages] = useState<UiMessage[]>([]);
  const [busy, setBusy] = useState(false);
  const historyRef = useRef<ChatTurn[]>([]);
  const activeRequestIdRef = useRef<string | null>(null);
  const pendingNamesRef = useRef<string[]>([]);
  const listRef = useRef<HTMLDivElement>(null);
  const stopRevealRef = useRef<(() => void) | null>(null);

  const stopReveal = () => {
    stopRevealRef.current?.();
    stopRevealRef.current = null;
  };

  const clearChat = () => {
    stopReveal();
    activeRequestIdRef.current = null;
    pendingNamesRef.current = [];
    historyRef.current = [];
    setMessages([]);
    setBusy(false);
    setInput("");
  };

  const catalog = useMemo(
    () => pickCatalogPois(catalogPois, districtName, streetName),
    [catalogPois, districtName, streetName],
  );

  const suggestions = useMemo(() => {
    const place = districtName || cityName || "这里";
    return [`${place}周末轻松的徒步`, `${place}适合新手的山`, `${place}附近的湖和湿地`];
  }, [cityName, districtName]);

  const scrollLogToEnd = () => {
    const log = listRef.current;
    if (!log) return;
    log.scrollTop = log.scrollHeight;
  };

  const lastMessage = messages[messages.length - 1];
  const itemStreamId = lastMessage?.role === "assistant" ? lastMessage.id : "";
  const itemStreamTarget = lastMessage?.role === "assistant" ? lastMessage.items.length : 0;
  const itemStreamShown = lastMessage?.role === "assistant" ? lastMessage.itemRevealCount ?? 0 : 0;

  useEffect(
    () => () => {
      stopRevealRef.current?.();
      stopRevealRef.current = null;
    },
    [],
  );

  useEffect(() => {
    if (!itemStreamId || itemStreamShown >= itemStreamTarget) return;
    const timer = window.setTimeout(() => {
      setMessages((prev) =>
        prev.map((msg) =>
          msg.id === itemStreamId
            ? { ...msg, itemRevealCount: Math.min((msg.itemRevealCount ?? 0) + 1, msg.items.length) }
            : msg,
        ),
      );
    }, nextItemRevealDelay(itemStreamShown));
    return () => window.clearTimeout(timer);
  }, [itemStreamId, itemStreamTarget, itemStreamShown]);

  useEffect(() => {
    if (itemStreamShown > 0) scrollLogToEnd();
  }, [itemStreamShown]);

  useEffect(() => {
    let cancelled = false;
    const unsubs: Array<() => void> = [];
    const attach = async (event: string, handler: Parameters<typeof listen>[1]) => {
      try {
        const unsub = await listen(event, handler);
        if (cancelled) {
          unsub();
          return;
        }
        unsubs.push(unsub);
      } catch (err) {
        console.error(err);
      }
    };
    void attach("explore-qa-progress", (event) => {
      const payload = event.payload as QaProgressPayload;
      if (payload.requestId !== activeRequestIdRef.current) return;
      setMessages((prev) => {
        const next = [...prev];
        const last = next[next.length - 1];
        if (last?.role === "assistant") {
          next[next.length - 1] = { ...last, progress: payload.message };
        }
        return next;
      });
    });
    void attach("explore-qa-item", (event) => {
      const payload = event.payload as QaItemPayload;
      if (payload.requestId !== activeRequestIdRef.current) return;
      const item: PanelItem | null =
        payload.kind === "route" && payload.route
          ? { kind: "route", route: payload.route, reason: payload.reason }
          : payload.kind === "spot" && payload.poi
            ? { kind: "spot", poi: payload.poi, reason: payload.reason }
            : null;
      if (!item) return;
      setMessages((prev) => {
        const next = [...prev];
        const last = next[next.length - 1];
        if (last?.role !== "assistant") return prev;
        if (last.items.some((existing) => sameQaItem(existing, item))) return prev;
        next[next.length - 1] = {
          ...last,
          items: [...last.items, item],
          progress: undefined,
        };
        return next;
      });
    });
    void attach("explore-qa-done", (event) => {
      const payload = event.payload as QaDonePayload;
      if (payload.requestId !== activeRequestIdRef.current) return;
      pendingNamesRef.current = payload.names ?? [];
      if (payload.emptyHint) {
        stopRevealRef.current?.();
        stopRevealRef.current = null;
        setMessages((prev) => {
          const next = [...prev];
          const last = next[next.length - 1];
          if (last?.role !== "assistant") return prev;
          next[next.length - 1] = {
            ...last,
            text: last.text ? `${last.text}\n${payload.emptyHint}` : payload.emptyHint || last.text,
            revealDone: true,
            progress: undefined,
          };
          return next;
        });
      }
    });
    return () => {
      cancelled = true;
      unsubs.forEach((unsub) => unsub());
    };
  }, []);

  const ask = async (question: string) => {
    const trimmed = question.trim();
    if (!trimmed || busy) return;
    if (!hasKey || !llmStatus.reachable) return;
    const requestId = crypto.randomUUID();
    stopReveal();
    activeRequestIdRef.current = requestId;
    pendingNamesRef.current = [];
    setInput("");
    setBusy(true);
    const userMessage: UiMessage = { id: `${requestId}-user`, role: "user", text: trimmed, items: [] };
    const assistantId = `${requestId}-assistant`;
    setMessages((prev) => [
      ...prev.map((msg) =>
        msg.role === "assistant"
          ? { ...msg, revealDone: true, itemRevealCount: msg.items.length }
          : msg,
      ),
      userMessage,
      {
        id: assistantId,
        role: "assistant",
        text: "",
        items: [],
        itemRevealCount: 0,
        revealDone: false,
        progress: "正在思考推荐…",
      },
    ]);
    requestAnimationFrame(scrollLogToEnd);

    try {
      const history = clipHistory(historyRef.current);
      const llmMessages = [
        { role: "system", content: QA_SYSTEM_PROMPT },
        ...history,
        {
          role: "user",
          content: buildUserPrompt({
            provinceName,
            cityName,
            districtName,
            streetName,
            selectedPoiName: selectedPoi?.name,
            catalog,
            question: trimmed,
          }),
        },
      ];
      const llm = await api.llmChat(requestId, llmMessages);
      if (requestId !== activeRequestIdRef.current) return;

      let parsed;
      try {
        parsed = parseQaLlmContent(llm.content);
      } catch {
        setMessages((prev) =>
          prev.map((msg) =>
            msg.id === assistantId
              ? {
                  ...msg,
                  text: "模型返回无法解析，请换个问法再试。",
                  revealDone: true,
                  progress: undefined,
                  error: "parse",
                }
              : msg,
          ),
        );
        return;
      }

      const stillCurrent = () => requestId === activeRequestIdRef.current;
      setMessages((prev) =>
        prev.map((msg) =>
          msg.id === assistantId
            ? { ...msg, progress: parsed.off_topic ? undefined : "正在核对推荐…" }
            : msg,
        ),
      );
      stopReveal();
      stopRevealRef.current = startRevealText(
        parsed.reply,
        (shown) => {
          if (!stillCurrent()) return;
          setMessages((prev) =>
            prev.map((msg) => (msg.id === assistantId ? { ...msg, text: shown } : msg)),
          );
        },
        () => {
          if (!stillCurrent()) return;
          setMessages((prev) =>
            prev.map((msg) => (msg.id === assistantId ? { ...msg, revealDone: true } : msg)),
          );
        },
      );

      if (parsed.off_topic || !parsed.candidates.length) {
        return;
      }

      const done = await api.resolveExploreCandidates({
        requestId,
        candidates: parsed.candidates.map((candidate) => ({
          kind: candidate.kind,
          name: candidate.name,
          city: candidate.city,
          searchKeyword: candidate.search_keyword,
          reason: candidate.reason,
        })),
        cityCode,
        cityName,
        districtName,
        streetName,
        question: trimmed,
      });
      if (requestId !== activeRequestIdRef.current) return;

      const names = done.names.length ? done.names : pendingNamesRef.current;
      if (names.length) {
        historyRef.current = clipHistory([
          ...historyRef.current,
          { role: "user", content: trimmed },
          { role: "assistant", content: compactAssistantHistory(parsed.reply, names) },
        ]);
      }
      setMessages((prev) =>
        prev.map((msg) => (msg.id === assistantId ? { ...msg, progress: undefined } : msg)),
      );
    } catch (err) {
      if (requestId !== activeRequestIdRef.current) return;
      const text = String(err);
      if (text.includes("问答已取消")) return;
      setMessages((prev) =>
        prev.map((msg) =>
          msg.id === assistantId
            ? {
                ...msg,
                text: text.replace(/^Error:\s*/, ""),
                revealDone: true,
                progress: undefined,
                error: "llm",
              }
            : msg,
        ),
      );
    } finally {
      if (requestId === activeRequestIdRef.current) {
        setBusy(false);
      }
    }
  };

  if (!hasKey) {
    return (
      <div className="explore-qa-panel">
        <div className="empty-state">
          请先在设置中填写问答 API Key 和模型，即可在这里问景点和徒步线。
        </div>
      </div>
    );
  }

  if (!llmStatus.reachable) {
    const checking = (llmStatus.reason || "").includes("正在检测");
    return (
      <div className="explore-qa-panel">
        <div className={`empty-state${checking ? "" : " is-danger"}`}>
          {checking ? LLM_CHECKING_HINT : llmStatus.reason || "问答接口暂时不可用"}
        </div>
      </div>
    );
  }

  return (
    <div className="explore-qa-panel">
      {!amapStatus.reachable ? (
        <CacheOnlyHint compact status={amapStatus} text={qaCacheOnlyHint(amapStatus)} />
      ) : null}
      <div className="explore-qa-log" ref={listRef}>
        {!messages.length && (
          <div className="explore-qa-empty">
            <p>只推荐自然景点和徒步线。可以试试：</p>
            <div className="explore-qa-suggestions">
              {suggestions.map((item) => (
                <button key={item} type="button" className="btn" onClick={() => void ask(item)}>
                  {item}
                </button>
              ))}
            </div>
          </div>
        )}
        {messages.map((message) => (
          <div key={message.id} className={`explore-qa-bubble explore-qa-${message.role}`}>
            {message.text ? <p>{message.text}</p> : null}
            {message.progress ? <p className="muted">{message.progress}</p> : null}
            {(message.role === "assistant"
              ? message.items.slice(0, message.itemRevealCount ?? 0)
              : message.items
            ).map((item, index) =>
              item.kind === "spot" ? (
                <div key={`${item.poi.poi_id}-${index}`} className="explore-qa-card">
                  {item.reason ? <div className="muted">{item.reason}</div> : null}
                  <ExplorePoiItem poi={item.poi} amapKey={amapKey} onSelect={onFocusPoi} />
                </div>
              ) : (
                <div key={`${item.route.id}-${index}`} className="explore-qa-card">
                  {item.reason ? <div className="muted">{item.reason}</div> : null}
                  <RouteCard
                    route={item.route}
                    onFavorite={async () => {
                      await api.toggleRouteFavorite(item.route);
                    }}
                    onVisited={async () => {
                      await api.toggleRouteVisited(item.route);
                    }}
                  />
                </div>
              ),
            )}
          </div>
        ))}
      </div>
      <form
        className="explore-qa-input"
        onSubmit={(event) => {
          event.preventDefault();
          void ask(input);
        }}
      >
        <input
          value={input}
          onChange={(event) => setInput(event.target.value)}
          placeholder={cityName ? `问问${cityName}附近去哪徒步` : "问问附近去哪徒步"}
          disabled={busy}
        />
        <button type="submit" className="btn btn-primary" disabled={busy || !input.trim()}>
          {busy ? "…" : "发送"}
        </button>
        <button
          type="button"
          className="btn"
          disabled={!messages.length && !busy}
          onClick={clearChat}
        >
          清空
        </button>
      </form>
    </div>
  );
}
