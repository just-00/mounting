import { useState } from "react";
import { api } from "../api";
import {
  friendlyLocateError,
  LOCATE_TIMEOUTS_MS,
  runLocateAttempts,
  shouldTryBrowserGeolocation,
  shouldTryNativeLocation,
  type LocateAttempt,
} from "../locateAttempts";
import { getBrowserCoordinates, locateRawProvince } from "../locateProvince";

interface Props {
  amapKey: string;
  unavailableMessage?: string;
  onLocated: (province: string) => void;
  onError: (message: string) => void;
}

export function LocateProvinceButton({
  amapKey,
  unavailableMessage,
  onLocated,
  onError,
}: Props) {
  const [loading, setLoading] = useState(false);

  const locate = async () => {
    const key = amapKey.trim();
    if (!key) {
      onError(unavailableMessage || "请先填写高德 API Key");
      return;
    }
    setLoading(true);
    try {
      const attempts: LocateAttempt[] = [];
      if (shouldTryNativeLocation()) {
        attempts.push({
          name: "native",
          timeoutMs: LOCATE_TIMEOUTS_MS.native,
          run: async () => {
            const coords = await api.getDeviceLocation();
            return api.locateCurrentProvince(key, coords.longitude, coords.latitude);
          },
        });
      }
      if (shouldTryBrowserGeolocation()) {
        attempts.push({
          name: "browser",
          timeoutMs: LOCATE_TIMEOUTS_MS.browser,
          run: async () => {
            const coords = await getBrowserCoordinates();
            return api.locateCurrentProvince(key, coords.longitude, coords.latitude);
          },
        });
      }
      attempts.push(
        {
          name: "js",
          timeoutMs: LOCATE_TIMEOUTS_MS.js,
          run: async () => {
            const rawProvince = await locateRawProvince(key);
            return api.locateCurrentProvince(key, undefined, undefined, rawProvince);
          },
        },
        {
          name: "ip",
          timeoutMs: LOCATE_TIMEOUTS_MS.ip,
          run: () => api.locateCurrentProvince(key),
        },
      );
      const province = await runLocateAttempts(attempts, LOCATE_TIMEOUTS_MS.overall);
      onLocated(province);
    } catch (error) {
      onError(friendlyLocateError(error));
    } finally {
      setLoading(false);
    }
  };

  return (
    <button className="btn" type="button" disabled={loading} onClick={locate}>
      {loading ? "定位中…" : "定位当前地址"}
    </button>
  );
}
