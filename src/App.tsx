import { useEffect, useState, type ReactNode } from "react";
import { api } from "./api";
import type { AppConfig, MainView, PoiRecord } from "./types";
import { TabBar } from "./components/TabBar";
import { DailySpotPage } from "./pages/DailySpotPage";
import { ExplorePage } from "./pages/ExplorePage";
import { Onboarding } from "./pages/Onboarding";
import { RecordsPage } from "./pages/RecordsPage";
import { RoutesPage } from "./pages/RoutesPage";
import { SettingsPage } from "./pages/SettingsPage";
import { preloadAmapScript } from "./components/AmapView";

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
  const [view, setView] = useState<MainView>("home");
  const [mountedViews, setMountedViews] = useState<Set<MainView>>(() => new Set(["home"]));
  const [loading, setLoading] = useState(true);
  const [exploreFocus, setExploreFocus] = useState<{
    poi: PoiRecord;
    token: number;
    mode?: "poi" | "place";
  } | null>(null);

  const openPoiInExplore = (poi: PoiRecord, mode: "poi" | "place" = "poi") => {
    setExploreFocus({ poi, token: Date.now(), mode });
    setView("explore");
  };

  useEffect(() => {
    setMountedViews((prev) => (prev.has(view) ? prev : new Set([...prev, view])));
  }, [view]);

  useEffect(() => {
    (async () => {
      const status = await api.getSetupStatus();
      const cfg = await api.getConfig();
      setConfig(cfg);
      if (status.onboarding_complete) {
        document.title = cfg.app_name || "走山";
      }
      setLoading(false);
      if (cfg.amap_key) void preloadAmapScript(cfg.amap_key);
    })().catch(console.error);
  }, []);

  if (loading) {
    return <div className="empty-state">启动中…</div>;
  }

  if (!config?.onboarding_complete) {
    return (
      <Onboarding
        onComplete={(next) => {
          setConfig(next);
          document.title = next.app_name || "走山";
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
          <DailySpotPage amapKey={config.amap_key} onOpenExplore={openPoiInExplore} />
        </TabPanel>
        <TabPanel active={view === "explore"} mounted={mountedViews.has("explore")} fill>
          <ExplorePage
            config={config}
            active={view === "explore"}
            focusPoi={exploreFocus}
          />
        </TabPanel>
        <TabPanel active={view === "routes"} mounted={mountedViews.has("routes")} fill>
          <RoutesPage amapKey={config.amap_key} />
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
            onSaved={(next) => {
              setConfig(next);
              document.title = next.app_name || "走山";
            }}
          />
        </TabPanel>
      </main>
    </div>
  );
}
