import { useEffect, useState } from "react";
import { api } from "../api";
import { CacheOnlyHint, emptyAmapStatus, hasAmapKey } from "../components/CacheOnlyHint";
import { LocateProvinceButton } from "../components/LocateProvinceButton";
import type { AmapStatus, AppConfig, ProvinceRef } from "../types";

interface Props {
  onComplete: (config: AppConfig) => void;
}

export function Onboarding({ onComplete }: Props) {
  const [step, setStep] = useState(1);
  const [storagePath, setStoragePath] = useState<string | null>(null);
  const [defaultStoragePath, setDefaultStoragePath] = useState<string | null>(null);
  const [amapKey, setAmapKey] = useState("");
  const [amapStatus, setAmapStatus] = useState<AmapStatus>(emptyAmapStatus);
  const [amapChecking, setAmapChecking] = useState(false);
  const [regions, setRegions] = useState<ProvinceRef[]>([]);
  const [selectedProvinces, setSelectedProvinces] = useState<string[]>([
    "上海市",
    "江苏省",
    "浙江省",
  ]);
  const [error, setError] = useState("");
  const [locateHint, setLocateHint] = useState("");

  useEffect(() => {
    if (step !== 3) return;
    const load = amapStatus.reachable ? api.getRegions() : api.getCachedRegions();
    load.then((data) => setRegions(data.provinces)).catch(console.error);
  }, [amapStatus.reachable, step]);

  useEffect(() => {
    let cancelled = false;
    api
      .defaultStorageDirectory()
      .then((path) => {
        if (cancelled) return;
        setDefaultStoragePath(path);
        setStoragePath((current) => current ?? path);
      })
      .catch((e) => {
        if (!cancelled) setError(String(e));
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const applyStorage = async (path: string) => {
    await api.initializeStorage(path);
    setStoragePath(path);
  };

  const pickStorage = async () => {
    try {
      const path = await api.pickStorageDirectory();
      if (!path) return;
      setError("");
      await applyStorage(path);
    } catch (e) {
      setError(String(e));
    }
  };

  const goToStep2 = async () => {
    if (!storagePath) {
      setError("请先选择存储目录");
      return;
    }
    try {
      setError("");
      await applyStorage(storagePath);
      setStep(2);
    } catch (e) {
      setError(String(e));
    }
  };

  const toggleProvince = (name: string) => {
    setSelectedProvinces((prev) =>
      prev.includes(name) ? prev.filter((p) => p !== name) : [...prev, name],
    );
  };

  const finish = async () => {
    try {
      if (!storagePath) {
        setError("请先选择存储目录");
        return;
      }
      const config = await api.getConfig();
      const cities: Record<string, string[]> = {};
      selectedProvinces.forEach((p) => {
        cities[p] = ["全部"];
      });
      const finalConfig = await api.completeOnboarding({
        ...config,
        storage_root: storagePath,
        amap_key: amapKey,
        app_name: "走山",
        recommendation: {
          provinces: selectedProvinces,
          cities,
        },
      });
      onComplete(finalConfig);
    } catch (e) {
      setError(String(e));
    }
  };

  return (
    <div className="card onboarding">
      <h1>欢迎使用走山</h1>
      <p className="muted">探索自然景点，记录你的徒步旅程</p>
      {error && <p style={{ color: "#b00020" }}>{error}</p>}

      {step === 1 && (
        <>
          <h3>步骤 1 / 4 · 选择存储目录</h3>
          <p className="muted">
            应用会在该目录下创建 db、media、cache 子目录。默认使用系统为本应用分配的数据目录，也可选择其他位置。
          </p>
          {storagePath && (
            <p className="storage-path">
              {defaultStoragePath && storagePath === defaultStoragePath
                ? "默认目录："
                : "已选择："}
              {storagePath}
            </p>
          )}
          <div className="step-actions">
            <button className="btn" onClick={pickStorage}>
              选择其他目录
            </button>
            <button className="btn btn-primary" onClick={goToStep2} disabled={!storagePath}>
              下一步
            </button>
          </div>
        </>
      )}

      {step === 2 && (
        <>
          <h3>步骤 2 / 4 · 高德 API Key</h3>
          <input
            className="onboarding-key-input"
            value={amapKey}
            onChange={(e) => setAmapKey(e.target.value)}
            placeholder="可留空，仅浏览已缓存数据"
          />
          {!hasAmapKey(amapKey) ? <CacheOnlyHint compact /> : null}
          <div className="step-actions">
            <button className="btn" onClick={() => setStep(1)}>
              上一步
            </button>
            <button
              className="btn btn-primary"
              onClick={async () => {
                try {
                  setError("");
                  const config = await api.getConfig();
                  await api.saveConfig({ ...config, amap_key: amapKey });
                  setAmapChecking(true);
                  const status = await api.checkAmapStatus();
                  setAmapStatus(status);
                  setStep(3);
                } catch (e) {
                  setError(String(e));
                } finally {
                  setAmapChecking(false);
                }
              }}
              disabled={amapChecking}
            >
              {amapChecking ? "正在检测高德连通…" : "下一步"}
            </button>
          </div>
        </>
      )}

      {step === 3 && (
        <>
          <h3>步骤 3 / 4 · 推荐区域</h3>
          <p className="muted">
            定位可选。Mac 需用打包后的走山.app 才会弹出系统定位权限；也可直接手动勾选省份。
          </p>
          <div className="region-toolbar">
            <LocateProvinceButton
              amapKey={amapKey}
              unavailableMessage={hasAmapKey(amapKey) ? undefined : "请先填写高德 API Key"}
              onLocated={(province) => {
                setError("");
                setLocateHint(`已定位并选择${province}`);
                setSelectedProvinces((prev) =>
                  prev.includes(province) ? prev : [...prev, province],
                );
              }}
              onError={(message) => {
                setLocateHint("");
                setError(message);
              }}
            />
          </div>
          {locateHint && <p className="muted">{locateHint}</p>}
          {!amapStatus.reachable ? <CacheOnlyHint compact status={amapStatus} /> : null}
          <div style={{ display: "flex", flexWrap: "wrap", gap: 8 }}>
            {regions.map((p) => (
              <label key={p.code} className="tag">
                <input
                  type="checkbox"
                  checked={selectedProvinces.includes(p.name)}
                  onChange={() => toggleProvince(p.name)}
                  style={{ marginRight: 6 }}
                />
                {p.name}
              </label>
            ))}
          </div>
          <div className="step-actions">
            <button className="btn" onClick={() => setStep(2)}>
              上一步
            </button>
            <button className="btn btn-primary" onClick={() => setStep(4)}>
              下一步
            </button>
          </div>
        </>
      )}

      {step === 4 && (
        <>
          <h3>步骤 4 / 4 · 完成</h3>
          <p className="muted">
            {amapStatus.reachable
              ? "进入应用后，将后台开始预拉 POI，并展示每日一景点。"
              : "进入应用后将浏览已缓存的景点和路线。填写可用的高德 Key 后可在线拉取全部省市。"}
          </p>
          <div className="step-actions">
            <button className="btn" onClick={() => setStep(3)}>
              上一步
            </button>
            <button className="btn btn-primary" onClick={finish}>
              进入走山
            </button>
          </div>
        </>
      )}
    </div>
  );
}
