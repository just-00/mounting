import { useEffect, useState } from "react";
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

export default function App() {
  const [config, setConfig] = useState<AppConfig | null>(null);
  const [view, setView] = useState<MainView>("home");
  const [loading, setLoading] = useState(true);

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
      <main className="content">
        {view === "home" && <DailySpotPage />}
        {view === "explore" && <ExplorePage config={config} />}
        {view === "routes" && <RoutesPage />}
        {view === "history" && <HistoryPage />}
        {view === "favorites" && <FavoritesPage />}
        {view === "settings" && (
          <SettingsPage
            config={config}
            onSaved={(next) => {
              setConfig(next);
              document.title = next.app_name || "mounting";
            }}
          />
        )}
      </main>
    </div>
  );
}
