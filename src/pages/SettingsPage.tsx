import { useCallback, useEffect, useState } from "react";
import { api } from "../api";
import { CacheOnlyHint, hasAmapKey } from "../components/CacheOnlyHint";
import { LocateProvinceButton } from "../components/LocateProvinceButton";
import { Toast } from "../components/Toast";
import type { AppConfig, ProvinceRef } from "../types";

interface Props {
  config: AppConfig;
  onSaved: (config: AppConfig) => void;
}

export function SettingsPage({ config, onSaved }: Props) {
  const [draft, setDraft] = useState(config);
  const [regions, setRegions] = useState<ProvinceRef[]>([]);
  const [message, setMessage] = useState("");
  const [toast, setToast] = useState<{ id: number; text: string } | null>(null);
  const dismissToast = useCallback(() => setToast(null), []);
  const showToast = (text: string) => setToast({ id: Date.now(), text });

  useEffect(() => setDraft(config), [config]);

  useEffect(() => {
    const load = hasAmapKey(draft.amap_key) ? api.getRegions() : api.getCachedRegions();
    load.then((data) => setRegions(data.provinces)).catch(console.error);
  }, [draft.amap_key]);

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
    try {
      const saved = await api.saveConfig(draft);
      onSaved(saved);
      showToast("设置已保存");
    } catch (err) {
      showToast(err instanceof Error ? err.message : "保存失败");
    }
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
      {toast && <Toast key={toast.id} text={toast.text} onDone={dismissToast} />}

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
        <label>高德 API Key（需同时开通Web服务+JS API）</label>
        <input
          value={draft.amap_key}
          onChange={(e) => setDraft({ ...draft, amap_key: e.target.value })}
        />
        {!hasAmapKey(draft.amap_key) ? <CacheOnlyHint compact /> : null}
      </div>

      <div className="field">
        <label>大模型 API Key</label>
        <input
          type="password"
          autoComplete="off"
          value={draft.llm_api_key ?? ""}
          onChange={(e) => setDraft({ ...draft, llm_api_key: e.target.value })}
        />
        <p className="field-hint">从平台复制完整 Key，不要带 Bearer。</p>
      </div>

      <div className="field">
        <label>大模型</label>
        <input
          value={draft.llm_model ?? ""}
          onChange={(e) => setDraft({ ...draft, llm_model: e.target.value })}
          placeholder="deepseek-chat"
        />
        <p className="field-hint">例如 deepseek-chat、gpt-4o-mini、glm-4.7-flash。</p>
      </div>

      <div className="field">
        <label>每日一景点来源省市</label>
        <div className="region-toolbar">
          <LocateProvinceButton
            amapKey={draft.amap_key}
            onLocated={(province) => {
              setMessage(`已定位并选择${province}`);
              setDraft((prev) => {
                if (prev.recommendation.provinces.includes(province)) return prev;
                return {
                  ...prev,
                  recommendation: {
                    provinces: [...prev.recommendation.provinces, province],
                    cities: { ...prev.recommendation.cities, [province]: ["全部"] },
                  },
                };
              });
            }}
            onError={setMessage}
          />
        </div>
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
        <p className="field-hint">默认选中省内全部市；更改后后台会预拉 POI，当日每日一景点不变。</p>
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
        {hasAmapKey(draft.amap_key) ? (
          <button
            className="btn"
            onClick={async () => {
              await api.startPoiPrefetch();
              setMessage("已开始后台 POI 预拉");
            }}
          >
            重新预拉 POI
          </button>
        ) : null}
      </div>
    </div>
  );
}
