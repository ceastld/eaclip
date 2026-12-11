export interface HostRequest {
  id: string;
  method: string;
  params?: unknown;
}

export interface HostError {
  code: string;
  message: string;
}

export interface HostResponse<T = unknown> {
  id: string;
  ok: boolean;
  result?: T;
  error?: HostError;
}

export interface HostPushEnvelope<T = unknown> {
  type: "event";
  eventName: string;
  data?: T;
}

export interface HostPingResult {
  bridge: boolean;
  apiPort: number;
  rpcPort?: number;
  devRpcUrl?: string;
}

declare global {
  interface Window {
    receiveFromHost?: (raw: unknown) => void;
    /** Queued host pushes before SPA binds {@link receiveFromHost} (boot script). */
    __clipHostPushQueue?: unknown[];
    __clipHostDeliverInbound?: (raw: unknown) => void;
    __clipHostInboundBootHook?: boolean;
    hostReady?: boolean;
    chrome?: {
      webview?: {
        postMessage?: (message: unknown) => void;
        addEventListener?: (type: "message", listener: (event: MessageEvent<unknown>) => void) => void;
      };
    };
  }
}

export {};
