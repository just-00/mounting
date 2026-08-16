import { useEffect, useState } from "react";
import { api } from "../api";
import type { AppConfig, ProvinceRef } from "../types";

interface Props {
  config: AppConfig;
  onSaved: (config: AppConfig) => void;
}

export function SettingsPage({ config, onSaved }: Props) {
  const [draft, setDraft] = useState(config);
  const [regions, setRegions] = useState<ProvinceRef[]>([]);
  const [message, setMessage] = useState("");

  useEffect(() => setDraft(config), [config]);

  useEffect(() => {
    api.getRegions().then((data) => setRegions(data.provinces)).catch(console.error);
  }, []);

  const toggleProvince = (name: string) => {
    setDraft((prev) => {
      const exists = prev.recommendation.provinces.includes(name);
      const provinces = exists
        ? prev.recommendation.provinces.filter((p) => p !== name)
        : [...prev.recommendation.provinces, name];
      const cities = { ...prev.recommendation.cities };
      if (!exists && !cities[name]) cities[name] = ["全部"];
      if (exists) delete cities[name];
      return {
        ...prev,
        recommendation: { provinces, cities },
      };
    });
  };

  const save = async () => {
    const saved = await api.saveConfig(draft);
    onSaved(saved);
    setMessage("设置已保存");
  };

  const pickNewRoot = async () => {
    const ok = window.confirm(
      "更改存储路径后，新路径将创建新的数据库，旧数据仍保留在原目录。如需迁移请自行复制整个文件夹。是否继续？",
    );
    if (!ok) return;
    const path = await api.pickStorageDirectory();
    if (!path) return;
    const saved = await api.changeStorageRoot(path);
    onSaved(saved);
    setDraft(saved);
    setMessage("存储路径已更新");
  };

  return (
    <div className="card onboarding">
      <h2>设置</h2>
      {message && <p className="muted">{message}</p>}

      <div className="field">
        <label>应用名称</label>
        <input
          value={draft.app_name}
          onChange={(e) => setDraft({ ...draft, app_name: e.target.value })}
        />
      </div>

      <div className="field">
        <label>存储根目录</label>
        <div style={{ display: "flex", gap: 8 }}>
          <input value={draft.storage_root || ""} readOnly style={{ flex: 1 }} />
          <button className="btn" onClick={pickNewRoot}>
            更改
          </button>
        </div>
      </div>

      <div className="field">
        <label>高德 API Key（需同时开通 Web 服务 + JS API）</label>
        <input
          value={draft.amap_key}
          onChange={(e) => setDraft({ ...draft, amap_key: e.target.value })}
        />
      </div>

      <div className="field">
        <label>推荐区域（省）</label>
        <div style={{ display: "flex", flexWrap: "wrap", gap: 8 }}>
          {regions.map((p) => (
            <label key={p.code} className="tag" style={{ cursor: "pointer" }}>
              <input
                type="checkbox"
                checked={draft.recommendation.provinces.includes(p.name)}
                onChange={() => toggleProvince(p.name)}
                style={{ marginRight: 6 }}
              />
              {p.name}
            </label>
          ))}
        </div>
        <p className="muted">默认选中省内全部市；更改区域后后台会预拉 POI，但当日每日一景点不变。</p>
      </div>

      <div className="field">
        <label>路线数据源</label>
        {Object.entries(draft.route_providers).map(([id, provider]) => (
          <label key={id} style={{ display: "block", marginBottom: 8 }}>
            <input
              type="checkbox"
              checked={provider.enabled}
              onChange={(e) =>
                setDraft({
                  ...draft,
                  route_providers: {
                    ...draft.route_providers,
                    [id]: { enabled: e.target.checked },
                  },
                })
              }
              style={{ marginRight: 8 }}
            />
            {id === "2bulu" ? "两步路" : id === "sixfoot" ? "六只脚" : id}
          </label>
        ))}
      </div>

      <div className="step-actions">
        <button className="btn btn-primary" onClick={save}>
          保存设置
        </button>
        <button
          className="btn"
          onClick={async () => {
            await api.clearRouteCache();
            setMessage("路线缓存已清空");
          }}
        >
          清空路线缓存
        </button>
        <button
          className="btn"
          onClick={async () => {
            await api.startPoiPrefetch();
            setMessage("已开始后台 POI 预拉");
          }}
        >
          重新预拉 POI
        </button>
      </div>
    </div>
  );
}
