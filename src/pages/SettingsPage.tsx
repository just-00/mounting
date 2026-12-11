import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "../api";
import {
  AMAP_CHECKING_HINT,
  CacheOnlyHint,
  hasAmapKey,
  LLM_CHECKING_HINT,
} from "../components/CacheOnlyHint";
import { LocateProvinceButton } from "../components/LocateProvinceButton";
import { Toast } from "../components/Toast";
import type { AmapStatus, AppConfig, LlmStatus, ProvinceRef } from "../types";

interface Props {
  config: AppConfig;
  amapStatus: AmapStatus;
  amapChecking?: boolean;
  llmStatus: LlmStatus;
  llmChecking?: boolean;
  onSaved: (config: AppConfig) => void | Promise<void>;
}

function sameConfig(a: AppConfig, b: AppConfig) {
  return JSON.stringify(a) === JSON.stringify(b);
}

export function SettingsPage({
  config,
  amapStatus,
  amapChecking = false,
  llmStatus,
  llmChecking = false,
  onSaved,
}: Props) {
  const [draft, setDraft] = useState(config);
  const [regions, setRegions] = useState<ProvinceRef[]>([]);
  const [message, setMessage] = useState("");
  const [toast, setToast] = useState<{ id: number; text: string } | null>(null);
  const dismissToast = useCallback(() => setToast(null), []);
  const showToast = (text: string) => setToast({ id: Date.now(), text });

  const draftRef = useRef(draft);
  const configRef = useRef(config);
  const onSavedRef = useRef(onSaved);
  const saveTimerRef = useRef<number | null>(null);
  draftRef.current = draft;
  configRef.current = config;
  onSavedRef.current = onSaved;

  const persist = useCallback(async (next: AppConfig) => {
    if (sameConfig(next, configRef.current)) return;
    try {
      const saved = await api.saveConfig(next);
      await onSavedRef.current(saved);
      if (sameConfig(draftRef.current, next)) setDraft(saved);
    } catch (err) {
      showToast(err instanceof Error ? err.message : "保存失败");
    }
  }, []);

  const flushSave = useCallback(() => {
    if (saveTimerRef.current != null) {
      window.clearTimeout(saveTimerRef.current);
      saveTimerRef.current = null;
    }
    void persist(draftRef.current);
  }, [persist]);

  const scheduleSave = useCallback(
    (next: AppConfig, immediate = false) => {
      setDraft(next);
      draftRef.current = next;
      if (saveTimerRef.current != null) {
        window.clearTimeout(saveTimerRef.current);
        saveTimerRef.current = null;
      }
      if (immediate) {
        void persist(next);
        return;
      }
      const amapChanged = next.amap_key.trim() !== configRef.current.amap_key.trim();
      const amapCleared = amapChanged && !next.amap_key.trim();
      const llmChanged =
        next.llm_api_key.trim() !== configRef.current.llm_api_key.trim() ||
        next.llm_model.trim() !== configRef.current.llm_model.trim() ||
        (next.llm_base_url ?? "").trim() !== (configRef.current.llm_base_url ?? "").trim();
      const llmCleared =
        llmChanged && (!next.llm_api_key.trim() || !next.llm_model.trim());
      const delay = amapCleared || llmCleared ? 0 : amapChanged || llmChanged ? 1000 : 300;
      saveTimerRef.current = window.setTimeout(() => {
        saveTimerRef.current = null;
        void persist(draftRef.current);
      }, delay);
    },
    [persist],
  );

  useEffect(() => {
    return () => {
      if (saveTimerRef.current != null) window.clearTimeout(saveTimerRef.current);
      const next = draftRef.current;
      if (!sameConfig(next, configRef.current)) {
        void api.saveConfig(next).then((saved) => onSavedRef.current(saved)).catch(console.error);
      }
    };
  }, []);

  useEffect(() => {
    const load = amapStatus.reachable ? api.getRegions() : api.getCachedRegions();
    load.then((data) => setRegions(data.provinces)).catch(console.error);
  }, [amapStatus.reachable]);

  const toggleProvince = (name: string) => {
    const prev = draftRef.current;
    const exists = prev.recommendation.provinces.includes(name);
    const provinces = exists
      ? prev.recommendation.provinces.filter((p) => p !== name)
      : [...prev.recommendation.provinces, name];
    const cities = { ...prev.recommendation.cities };
    if (!exists && !cities[name]) cities[name] = ["全部"];
    if (exists) delete cities[name];
    scheduleSave(
      {
        ...prev,
        recommendation: { provinces, cities },
      },
      true,
    );
  };

  const pickNewRoot = async () => {
    const ok = window.confirm(
      "更改存储路径后，新路径将创建新的数据库，旧数据仍保留在原目录。如需迁移请自行复制整个文件夹。是否继续？",
    );
    if (!ok) return;
    flushSave();
    const path = await api.pickStorageDirectory();
    if (!path) return;
    const saved = await api.changeStorageRoot(path);
    await onSaved(saved);
    setDraft(saved);
    draftRef.current = saved;
    setMessage("存储路径已更新");
  };

  return (
    <div className="card onboarding">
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
          onChange={(e) => scheduleSave({ ...draftRef.current, amap_key: e.target.value })}
          onBlur={flushSave}
        />
        {amapChecking ? (
          <p className="field-hint">{AMAP_CHECKING_HINT}</p>
        ) : !amapStatus.reachable ? (
          <CacheOnlyHint compact status={amapStatus} />
        ) : null}
      </div>

      <div className="field">
        <label>大模型</label>
        <input
          value={draft.llm_model ?? ""}
          onChange={(e) => scheduleSave({ ...draftRef.current, llm_model: e.target.value })}
          onBlur={flushSave}
          placeholder="deepseek-chat"
        />
        <p className="field-hint">例如 deepseek-chat、gpt-4o-mini、glm-4.7-flash。</p>
      </div>

      <div className="field">
        <label>大模型 API Key</label>
        <input
          type="password"
          autoComplete="off"
          value={draft.llm_api_key ?? ""}
          onChange={(e) => scheduleSave({ ...draftRef.current, llm_api_key: e.target.value })}
          onBlur={flushSave}
        />
        {llmChecking ? (
          <p className="field-hint">{LLM_CHECKING_HINT}</p>
        ) : !llmStatus.reachable ? (
          <CacheOnlyHint compact text={llmStatus.reason || "问答接口暂时不可用"} />
        ) : (
          <p className="field-hint">从平台复制完整 Key，不要带 Bearer。</p>
        )}
      </div>

      <div className="field">
        <label>每日一景点来源省市</label>
        <div className="region-toolbar">
          <LocateProvinceButton
            amapKey={config.amap_key}
            unavailableMessage={
              hasAmapKey(config.amap_key) ? undefined : "请先填写高德 API Key"
            }
            onLocated={(province) => {
              setMessage(`已定位并选择${province}`);
              const prev = draftRef.current;
              if (prev.recommendation.provinces.includes(province)) return;
              scheduleSave(
                {
                  ...prev,
                  recommendation: {
                    provinces: [...prev.recommendation.provinces, province],
                    cities: { ...prev.recommendation.cities, [province]: ["全部"] },
                  },
                },
                true,
              );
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
        <button
          className="btn"
          onClick={async () => {
            await api.clearRouteCache();
            setMessage("路线缓存已清空");
          }}
        >
          清空路线缓存
        </button>
        {amapStatus.reachable ? (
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
