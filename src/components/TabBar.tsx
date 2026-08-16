import type { AppConfig, MainView } from "../types";

interface Props {
  config: AppConfig;
  current: MainView;
  onChange: (view: MainView) => void;
}

export function TabBar({ config, current, onChange }: Props) {
  const tabs = [...config.tabs]
    .filter((t) => t.enabled)
    .sort((a, b) => a.order - b.order);

  return (
    <div className="tab-bar">
      <button
        className={`tab-button ${current === "home" ? "active" : ""}`}
        onClick={() => onChange("home")}
      >
        每日一景点
      </button>
      {tabs.map((tab) => (
        <button
          key={tab.id}
          className={`tab-button ${current === tab.id ? "active" : ""}`}
          onClick={() => onChange(tab.id as MainView)}
        >
          {tab.label}
        </button>
      ))}
    </div>
  );
}
