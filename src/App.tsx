import { useEffect, useState, type ReactNode } from "react";
import { api } from "./api";
import type { AppConfig, MainView } from "./types";
import { DailySpotPage } from "./components/DailySpotPage";
import { ExplorePage } from "./components/ExplorePage";
import { FavoritesPage } from "./components/FavoritesPage";
import { HistoryPage } from "./components/HistoryPage";
import { Onboarding } from "./components/Onboarding";
import { RoutesPage } from "./components/RoutesPage";
import { SettingsPage } from "./components/SettingsPage";
import { TabBar } from "./components/TabBar";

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

  useEffect(() => {
    setMountedViews((prev) => (prev.has(view) ? prev : new Set([...prev, view])));
  }, [view]);

  useEffect(() => {
    (async () => {
      const status = await api.getSetupStatus();
      const cfg = await api.getConfig();
      setConfig(cfg);
      if (status.onboarding_complete) {
        document.title = cfg.app_name || "mounting";
      }
      setLoading(false);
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
          document.title = next.app_name || "mounting";
        }}
      />
    );
  }

  return (
    <div className="app-shell">
      <header className="topbar">
        <div className="brand">{config.app_name || "mounting"}</div>
        <TabBar config={config} current={view} onChange={setView} />
      </header>
      <main className={`content${view === "explore" || view === "routes" ? " content-fit" : ""}`}>
        <TabPanel active={view === "home"} mounted={mountedViews.has("home")}>
          <DailySpotPage />
        </TabPanel>
        <TabPanel active={view === "explore"} mounted={mountedViews.has("explore")} fill>
          <ExplorePage config={config} active={view === "explore"} />
        </TabPanel>
        <TabPanel active={view === "routes"} mounted={mountedViews.has("routes")} fill>
          <RoutesPage />
        </TabPanel>
        <TabPanel active={view === "history"} mounted={mountedViews.has("history")}>
          <HistoryPage active={view === "history"} />
        </TabPanel>
        <TabPanel active={view === "favorites"} mounted={mountedViews.has("favorites")}>
          <FavoritesPage active={view === "favorites"} />
        </TabPanel>
        <TabPanel active={view === "settings"} mounted={mountedViews.has("settings")}>
          <SettingsPage
            config={config}
            onSaved={(next) => {
              setConfig(next);
              document.title = next.app_name || "mounting";
            }}
          />
        </TabPanel>
      </main>
    </div>
  );
}
