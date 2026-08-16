import { useEffect, useState } from "react";
import { api } from "../api";
import type { AppConfig, ProvinceRef } from "../types";

interface Props {
  onComplete: (config: AppConfig) => void;
}

export function Onboarding({ onComplete }: Props) {
  const [step, setStep] = useState(1);
  const [storagePath, setStoragePath] = useState<string | null>(null);
  const [amapKey, setAmapKey] = useState("");
  const [regions, setRegions] = useState<ProvinceRef[]>([]);
  const [selectedProvinces, setSelectedProvinces] = useState<string[]>([]);
  const [error, setError] = useState("");

  useEffect(() => {
    api.getRegions().then((data) => setRegions(data.provinces)).catch(console.error);
  }, []);

  const pickStorage = async () => {
    const path = await api.pickStorageDirectory();
    if (!path) return;
    setStoragePath(path);
    await api.initializeStorage(path);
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
        app_name: "mounting",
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
      <h1>欢迎使用 mounting</h1>
      <p className="muted">探索自然景点，记录你的徒步旅程</p>
      {error && <p style={{ color: "#b00020" }}>{error}</p>}

      {step === 1 && (
        <>
          <h3>步骤 1 / 4 · 选择存储目录</h3>
          <p className="muted">
            应用会在该目录下创建 db、media、cache 子目录。请选择一个你有写入权限的位置。
          </p>
          <div className="step-actions">
            <button className="btn btn-primary" onClick={pickStorage}>
              选择目录
            </button>
            {storagePath && (
              <button className="btn" onClick={() => setStep(2)}>
                下一步
              </button>
            )}
          </div>
          {storagePath && <p>已选择：{storagePath}</p>}
        </>
      )}

      {step === 2 && (
        <>
          <h3>步骤 2 / 4 · 高德 API Key</h3>
          <input
            value={amapKey}
            onChange={(e) => setAmapKey(e.target.value)}
            placeholder="请输入 Web 服务 + JS API Key"
          />
          <div className="step-actions">
            <button className="btn" onClick={() => setStep(1)}>
              上一步
            </button>
            <button className="btn btn-primary" onClick={() => setStep(3)}>
              下一步
            </button>
          </div>
        </>
      )}

      {step === 3 && (
        <>
          <h3>步骤 3 / 4 · 推荐区域</h3>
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
          <p className="muted">进入应用后，将后台开始预拉 POI，并展示每日一景点。</p>
          <div className="step-actions">
            <button className="btn" onClick={() => setStep(3)}>
              上一步
            </button>
            <button className="btn btn-primary" onClick={finish}>
              进入 mounting
            </button>
          </div>
        </>
      )}
    </div>
  );
}
