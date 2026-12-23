import { isTauriClipHost } from "../core/clipHostEnvironment";
import { devApiPortOverrideChangedEventName, syncLocalApiPortFromHost } from "../core/localBackendEndpoint";
import { closeDevRpcEventStream, initDevRpcEventStream } from "./devRpcEventStream";
import { onHostEvent, deliverHostPushEnvelope } from "./hostEvents";
import { installHostInboundListener } from "./hostPushInbound";
import { createTransport, HttpTransport, resolveTransportName, type HostTransport } from "./transports";
import { HostBridgeMethods } from "./methods";
import type { HostPingResult } from "./types";

let transport: HostTransport | null = null;

let bridgeInitHookInstalled = false;

/**
 * Reuse the live transport: swapping it rebinds the WebView2 inbound deliver to a
 * fresh pending map, so requests already in flight would never settle and their
 * callers would hang forever (each realtime connection calls initHostBridge).
 */
function ensureTransport(): HostTransport {
  if (transport !== null && transport.name === resolveTransportName()) {
    return transport;
  }

  transport = createTransport();
  transport.init?.();
  return transport;
}

export function initHostBridge(): void {
  ensureTransport();
  if (isTauriClipHost()) {
    installHostInboundListener(deliverHostPushEnvelope);
  }
  initDevRpcEventStream();

  if (
    typeof window !== "undefined" &&
    window.chrome?.webview?.postMessage &&
    !isTauriClipHost() &&
    (window as unknown as { __CLIPHOST_FORCE_HTTP_RPC__?: unknown }).__CLIPHOST_FORCE_HTTP_RPC__ !== true
  ) {
    void pingHost()
      .then((result) => {
        if (typeof result.apiPort === "number" && Number.isFinite(result.apiPort)) {
          syncLocalApiPortFromHost(result.apiPort);
        }
      })
      .catch(() => undefined);
  }

  if (bridgeInitHookInstalled || !import.meta.env.DEV || typeof window === "undefined") {
    return;
  }
  bridgeInitHookInstalled = true;
  window.addEventListener(devApiPortOverrideChangedEventName, () => {
    closeDevRpcEventStream();
    transport = null;
    ensureTransport();
    initDevRpcEventStream();
  });
}

export function isBridgeRpcEnabled(): boolean {
  if (import.meta.env.PROD) {
    return Boolean(window.chrome?.webview?.postMessage);
  }

  return true;
}

export function isBridgeFallbackError(error: unknown): boolean {
  const code = (error as Error & { code?: string })?.code;
  if (code === "NOT_SUPPORTED" || code === "RPC_UNAVAILABLE") {
    return true;
  }

  const message = (error as Error)?.message ?? "";
  return (
    message.includes("无法连接 EaClip RPC") ||
    message.includes("无法连接 ClipHost RPC") ||
    message.includes("RPC 服务不可用") ||
    message.includes("RPC HTTP 404") ||
    message.includes("RPC HTTP 500") ||
    message.includes("RPC HTTP 502") ||
    message.includes("RPC HTTP 504") ||
    message.includes("WebView2 bridge not available")
  );
}

/**
 * @deprecated Prefer `callHost` for methods registered in `host-bridge.idl.yaml`.
 * Dev browser uses {@link HttpTransport} (`POST /api/rpc`); REST fallback is no longer needed for bridged methods.
 */
export async function tryBridgeOrHttp<T>(
  method: string,
  params: unknown,
  httpFallback: () => Promise<T>
): Promise<T> {
  if (!isBridgeRpcEnabled()) {
    return httpFallback();
  }

  try {
    return await callHost<T>(method, params);
  } catch (error) {
    if (isBridgeFallbackError(error)) {
      return httpFallback();
    }
    throw error;
  }
}

function isForcedTauriHttpRpc(): boolean {
  return (
    isTauriClipHost() ||
    (window as unknown as { __CLIPHOST_FORCE_HTTP_RPC__?: unknown }).__CLIPHOST_FORCE_HTTP_RPC__ === true
  );
}

export function callHost<T>(method: string, params?: unknown): Promise<T> {
  // Do not reuse a Fast-Refresh WebViewTransport singleton: WRY never answers
  // native object postMessage, which leaves the clipboard list at 总数: 0.
  if (isForcedTauriHttpRpc()) {
    return new HttpTransport().call<T>(method, params);
  }
  // A slow C# request must never be replayed into the isolated Rust database.
  return ensureTransport().call<T>(method, params);
}

export function onBridgeEvent(eventName: string, handler: (data: unknown) => void): () => void {
  return onHostEvent(eventName, handler);
}

export function pingHost(): Promise<HostPingResult> {
  return callHost<HostPingResult>(HostBridgeMethods.Ping);
}
