import { callHost } from "../bridge/hostClient";
import { HostBridgeMethods } from "../bridge/methods";

export type MobileSyncClient = {
  id: string;
  deviceId: string;
  name: string;
  lastSeen: string | null;
  role: "client";
  capabilities: string[];
};

export type MobileSyncStatus = {
  version: 1;
  desktopId: string;
  enabled: boolean;
  receiveEnabled: boolean;
  sendEnabled: boolean;
  listenerRunning: boolean;
  clients: MobileSyncClient[];
  error: string | null;
  limits: {
    maxTextBytes: number;
    maxImageBytes: number;
    maxImagePixels: number;
    maxMediaCacheBytes: number;
  };
};

export type MobileSyncConfig = Partial<Pick<MobileSyncStatus, "enabled" | "receiveEnabled" | "sendEnabled">>;

export type MobileSyncInvitation = {
  protocolVersion: 1;
  desktopId: string;
  name: string;
  httpsUrl: string;
  httpsUrls: string[];
  certificateSha256: string;
  pairCode: string;
  pairing: { code: string; expiresAtUtc: string; attemptsRemaining: number };
  capabilities: string[];
};

function request<T>(method: string, params?: unknown): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = window.setTimeout(() => reject(new Error("手机同步请求超时，请重试。")), 12000);
    callHost<T>(method, params).then(
      (value) => { window.clearTimeout(timer); resolve(value); },
      (error: unknown) => { window.clearTimeout(timer); reject(error); }
    );
  });
}

export const mobileSyncApi = {
  getStatus(): Promise<MobileSyncStatus> {
    return request(HostBridgeMethods.MobileSyncStatusGet);
  },
  updateConfig(config: MobileSyncConfig): Promise<MobileSyncStatus> {
    return request(HostBridgeMethods.MobileSyncConfigUpdate, config);
  },
  getInvitation(): Promise<MobileSyncInvitation> {
    return request(HostBridgeMethods.MobileSyncInvitationGet);
  },
  forgetClient(deviceId: string): Promise<void> {
    return request(HostBridgeMethods.MobileSyncClientForget, { deviceId });
  }
};
