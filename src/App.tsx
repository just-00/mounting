import { useEffect, useState, type ReactNode } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "./api";
import type { AmapStatus, AppConfig, LlmStatus, MainView, PoiRecord } from "./types";
import { TabBar } from "./components/TabBar";
import { DailySpotPage } from "./pages/DailySpotPage";
import { ExplorePage } from "./pages/ExplorePage";
import { Onboarding } from "./pages/Onboarding";
import { RecordsPage } from "./pages/RecordsPage";
import { RoutesPage } from "./pages/RoutesPage";
import { SettingsPage } from "./pages/SettingsPage";
import { preloadAmapScript } from "./components/AmapView";
import { emptyAmapStatus, emptyLlmStatus, LLM_CHECKING_HINT } from "./components/CacheOnlyHint";

function TabPanel({
  active,
  mounted,
  fill,
  children,
}: {
  active: boolean;
  mounted: boolean;
  fill?: boolean;
  children: ReactNode;
}) {
  if (!mounted) return null;
  return (
    <div
      className={fill ? "tab-panel-fill" : undefined}
      style={{
        display: active ? (fill ? "flex" : "block") : "none",
        flexDirection: fill ? "column" : undefined,
      }}
      aria-hidden={!active}
    >
      {children}
    </div>
  );
}

export default function App() {
  const [config, setConfig] = useState<AppConfig | null>(null);
  const [amapStatus, setAmapStatus] = useState<AmapStatus>(emptyAmapStatus);
  const [amapChecking, setAmapChecking] = useState(false);
  const [llmStatus, setLlmStatus] = useState<LlmStatus>(emptyLlmStatus);
  const [llmChecking, setLlmChecking] = useState(false);
  const [view, setView] = useState<MainView>("home");
  const [mountedViews, setMountedViews] = useState<Set<MainView>>(() => new Set(["home"]));
  const [loading, setLoading] = useState(true);
  const [bootMessage, setBootMessage] = useState("启动中…");
  const [exploreFocus, setExploreFocus] = useState<{
    poi: PoiRecord;
    token: number;
    mode?: "poi" | "place";
  } | null>(null);

  const openPoiInExplore = (poi: PoiRecord, mode: "poi" | "place" = "poi") => {
    setExploreFocus({ poi, token: Date.now(), mode });
    setView("explore");
  };

  const applyAmapStatus = (status: AmapStatus, key: string) => {
    setAmapStatus(status);
    if (key.trim()) void preloadAmapScript(key);
  };

  const refreshAmapStatus = async (key: string) => {
    setAmapChecking(true);
    try {
      const status = await api.checkAmapStatus();
      applyAmapStatus(status, key);
      return status;
    } finally {
      setAmapChecking(false);
    }
  };

  const refreshLlmStatus = async () => {
    setLlmChecking(true);
    try {
      const status = await api.checkLlmStatus();
      setLlmStatus(status);
      return status;
    } catch (err) {
      console.error(err);
      setLlmStatus({ reachable: false, reason: "无法连接模型接口，请检查网络和接口地址后重试" });
    } finally {
      setLlmChecking(false);
    }
  };

  useEffect(() => {
    setMountedViews((prev) => (prev.has(view) ? prev : new Set([...prev, view])));
  }, [view]);

  useEffect(() => {
    let cancelled = false;
    const unlistens: Array<() => void> = [];
    listen<AmapStatus>("amap-status", (event) => {
      if (!cancelled) setAmapStatus(event.payload);
    }).then((fn) => {
      if (cancelled) fn();
      else unlistens.push(fn);
    });
    listen<LlmStatus>("llm-status", (event) => {
      if (!cancelled) setLlmStatus(event.payload);
    }).then((fn) => {
      if (cancelled) fn();
      else unlistens.push(fn);
    });
    return () => {
      cancelled = true;
      unlistens.forEach((fn) => fn());
    };
  }, []);

  useEffect(() => {
    (async () => {
      const status = await api.getSetupStatus();
      const cfg = await api.getConfig();
      setConfig(cfg);
      if (status.onboarding_complete) {
        document.title = cfg.app_name || "走山";
        setBootMessage("正在检测高德连通…");
        setAmapChecking(true);
        try {
          const amap = await api.checkAmapStatus();
          applyAmapStatus(amap, cfg.amap_key);
        } finally {
          setAmapChecking(false);
        }
        void refreshLlmStatus();
      }
      setLoading(false);
    })().catch(console.error);
  }, []);

  if (loading) {
    return <div className="empty-state">{bootMessage}</div>;
  }

  if (!config?.onboarding_complete) {
    return (
      <Onboarding
        onComplete={async (next) => {
          setBootMessage("正在检测高德连通…");
          setLoading(true);
          setConfig(next);
          document.title = next.app_name || "走山";
          await refreshAmapStatus(next.amap_key);
          void refreshLlmStatus();
          setLoading(false);
        }}
      />
    );
  }

  return (
    <div className="app-shell">
      <header className="topbar">
        <div className="brand">{config.app_name || "走山"}</div>
        <TabBar config={config} current={view} onChange={setView} />
      </header>
      <main className={`content${view === "explore" || view === "routes" ? " content-fit" : ""}`}>
        <TabPanel active={view === "home"} mounted={mountedViews.has("home")}>
          <DailySpotPage
            cacheOnly={!amapStatus.reachable}
            onOpenExplore={openPoiInExplore}
          />
        </TabPanel>
        <TabPanel active={view === "explore"} mounted={mountedViews.has("explore")} fill>
          <ExplorePage
            config={config}
            amapStatus={amapStatus}
            llmStatus={llmStatus}
            active={view === "explore"}
            focusPoi={exploreFocus}
          />
        </TabPanel>
        <TabPanel active={view === "routes"} mounted={mountedViews.has("routes")} fill>
          <RoutesPage />
        </TabPanel>
        <TabPanel active={view === "history"} mounted={mountedViews.has("history")}>
          <RecordsPage mode="history" active={view === "history"} />
        </TabPanel>
        <TabPanel active={view === "favorites"} mounted={mountedViews.has("favorites")}>
          <RecordsPage mode="favorites" active={view === "favorites"} />
        </TabPanel>
        <TabPanel active={view === "settings"} mounted={mountedViews.has("settings")}>
          <SettingsPage
            config={config}
            amapStatus={amapStatus}
            amapChecking={amapChecking}
            llmStatus={llmStatus}
            llmChecking={llmChecking}
            onSaved={async (next) => {
              const shouldReprobeAmap =
                next.amap_key.trim() !== config.amap_key.trim() ||
                next.storage_root !== config.storage_root;
              const shouldReprobeLlm =
                next.llm_api_key.trim() !== config.llm_api_key.trim() ||
                next.llm_model.trim() !== config.llm_model.trim() ||
                (next.llm_base_url ?? "").trim() !== (config.llm_base_url ?? "").trim() ||
                next.storage_root !== config.storage_root;
              setConfig(next);
              document.title = next.app_name || "走山";
              if (shouldReprobeAmap) {
                setAmapStatus({ reachable: false, reason: "正在检测高德连通…" });
              }
              if (shouldReprobeLlm) {
                setLlmStatus({ reachable: false, reason: LLM_CHECKING_HINT });
                void refreshLlmStatus();
              }
              await refreshAmapStatus(next.amap_key);
            }}
          />
        </TabPanel>
      </main>
    </div>
  );
}
