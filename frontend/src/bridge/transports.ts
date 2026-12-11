import "./types";
import { isTauriClipHost } from "../core/clipHostEnvironment";
import { getDevRpcEndpoint } from "../core/localBackendEndpoint";
import { bindWebViewInboundDeliver } from "./hostPushInbound";
import { HostBridgeMethods } from "./methods";
import type { HostResponse } from "./types";

function createRpcRequestId(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }

  return `rpc-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
}

function createHostError(message: string, response?: HostResponse): Error {
  const error = new Error(message);
  if (response?.error?.code) {
    (error as Error & { code?: string }).code = response.error.code;
  }
  return error;
}

/** Vite http-proxy empty 500, C#/Rust `{ error }`, or JSON-RPC `{ error: { message } }`. */
function parseRpcHttpErrorMessage(text: string): string {
  const trimmed = text.trim();
  if (!trimmed) {
    return "";
  }
  try {
    const parsed = JSON.parse(trimmed) as {
      error?: { message?: string } | string;
      message?: string;
    };
    if (typeof parsed.error === "object" && parsed.error?.message?.trim()) {
      return parsed.error.message.trim();
    }
    if (typeof parsed.error === "string" && parsed.error.trim()) {
      return parsed.error.trim();
    }
    if (typeof parsed.message === "string" && parsed.message.trim()) {
      return parsed.message.trim();
    }
  } catch {
    // Body is not JSON (proxy HTML, plain text).
  }
  return trimmed.length > 300 ? `${trimmed.slice(0, 300)}…` : trimmed;
}

export interface HostTransport {
  readonly name: string;
  call<T>(method: string, params?: unknown): Promise<T>;
  init?(): void;
}

/** WebView2 caps HTTP/1.1 connections; hung RPC without abort leaves the clipboard list empty. */
const RPC_FETCH_TIMEOUT_MS = 8000;

function rpcFetchTimeoutMs(method: string): number | undefined {
  // Native pickers complete when the user confirms or cancels. A transport
  // timeout cannot close the native window, and must not invite a second one.
  if (
    method === HostBridgeMethods.ClipUiPickFolder ||
    method === HostBridgeMethods.ClipUiPickFiles ||
    method === HostBridgeMethods.ClipUiPickDirectories
  ) {
    return undefined;
  }
  // Windows may inspect a new executable before ShellExecuteExW returns.
  // Keep that one launch pending rather than invite a duplicate after 8s.
  if (isTauriClipHost() && (
    method === HostBridgeMethods.ClipShellOpenPath ||
    method === HostBridgeMethods.ClipShellOpenUri ||
    method === HostBridgeMethods.ClipItemsOpenPath ||
    method === HostBridgeMethods.ClipShellRevealPath ||
    method === HostBridgeMethods.ClipItemsReveal ||
    method === HostBridgeMethods.PanelItemInvoke
  )) {
    return 120000;
  }
  return RPC_FETCH_TIMEOUT_MS;
}

// One value per loaded renderer document. Host navigation retires its prior value, so a
// delayed postMessage cannot register an editor in the next document's lifetime.
export const webViewDocumentId = createRpcRequestId();

const HTTP_DOCUMENT_HEARTBEAT_MS = 30_000;
const httpDocumentOpens = new Map<string, Promise<string | null>>();
const httpDocuments = new Map<string, string>();
let httpDocumentUnloadHooked = false;

/** `host.ping` with documentLease=open is optional on older backends. */
function ensureHttpDocument(endpoint: string): Promise<string | null> {
  const existing = httpDocumentOpens.get(endpoint);
  if (existing) return existing;

  const opening = (async (): Promise<string | null> => {
    const response = await fetch(endpoint, {
      method: "POST",
      headers: { "Content-Type": "application/json; charset=utf-8" },
      body: JSON.stringify({ id: createRpcRequestId(), method: HostBridgeMethods.Ping,
        params: { documentLease: "open" } }),
      signal: abortSignalWithTimeout(RPC_FETCH_TIMEOUT_MS)
    });
    if (!response.ok) throw new Error(`RPC HTTP ${response.status}`);
    const result = await response.json() as HostResponse<{ documentId?: string }>;
    if (!result.ok) throw createHostError(result.error?.message ?? "Host error", result);
    const documentId = result.result?.documentId;
    if (!documentId) return null;

    httpDocuments.set(endpoint, documentId);
    window.setInterval(() => {
      void fetch(endpoint, {
        method: "POST",
        headers: { "Content-Type": "application/json; charset=utf-8" },
        body: JSON.stringify({ id: createRpcRequestId(), method: HostBridgeMethods.Ping, documentId }),
        signal: abortSignalWithTimeout(RPC_FETCH_TIMEOUT_MS)
      }).catch(() => undefined);
    }, HTTP_DOCUMENT_HEARTBEAT_MS);

    if (!httpDocumentUnloadHooked) {
      httpDocumentUnloadHooked = true;
      window.addEventListener("pagehide", () => {
        for (const [url, id] of httpDocuments) {
          const body = new Blob([JSON.stringify({ id: createRpcRequestId(),
            method: HostBridgeMethods.Ping, params: { documentLease: "close" },
            documentId: id })], { type: "text/plain; charset=utf-8" });
          if (!navigator.sendBeacon?.(url, body)) {
            void fetch(url, { method: "POST", body, keepalive: true }).catch(() => undefined);
          }
        }
      });
      // A restored back/forward-cache page has already closed its server lease.
      window.addEventListener("pageshow", (event) => {
        if (event.persisted) window.location.reload();
      });
    }
    return documentId;
  })().catch((error: unknown) => {
    httpDocumentOpens.delete(endpoint);
    throw error;
  });
  httpDocumentOpens.set(endpoint, opening);
  return opening;
}

export class WebViewTransport implements HostTransport {
  readonly name = "webview";

  private documentReady: Promise<void> | null = null;

  private readonly pending = new Map<
    string,
    {
      resolve: (value: unknown) => void;
      reject: (error: Error) => void;
    }
  >();

  init(): void {
    bindWebViewInboundDeliver(this.pending);
  }

  call<T>(method: string, params?: unknown): Promise<T> {
    if (method === HostBridgeMethods.ClipWebSessionCreate) {
      // WebView2 does not order postMessage against navigation events. Establish
      // the document id with an answered native RPC before any pending owner can
      // be created. If navigation destroys this renderer first, create never runs.
      if (!this.documentReady) {
        this.documentReady = this.callRaw(HostBridgeMethods.Ping).then(
          () => undefined,
          (error) => {
            this.documentReady = null;
            throw error;
          }
        );
      }
      return this.documentReady.then(() => this.callRaw<T>(method, params));
    }
    return this.callRaw<T>(method, params);
  }

  private callRaw<T>(method: string, params?: unknown): Promise<T> {
    // Stale singleton may still be "webview" after HMR; Tauri never answers native postMessage.
    if (
      isTauriClipHost() ||
      (window as unknown as { __CLIPHOST_FORCE_HTTP_RPC__?: unknown }).__CLIPHOST_FORCE_HTTP_RPC__ === true
    ) {
      return new HttpTransport().call<T>(method, params);
    }

    const id = createRpcRequestId();
    const payload = { id, method, params, documentId: webViewDocumentId };

    return new Promise<T>((resolve, reject) => {
      let settled = false;
      const finish = (run: () => void): void => {
        if (settled) {
          return;
        }
        settled = true;
        if (hardTimer !== undefined) window.clearTimeout(hardTimer);
        this.pending.delete(id);
        run();
      };

      const timeoutMs = rpcFetchTimeoutMs(method);
      const hardTimer = timeoutMs === undefined ? undefined : window.setTimeout(() => {
        finish(() => {
          const httpError = new Error("无法连接 ClipHost RPC") as Error & { code?: string };
          httpError.code = "RPC_UNAVAILABLE";
          reject(httpError);
        });
      }, timeoutMs);

      this.pending.set(id, {
        resolve: (value) => {
          finish(() => resolve(value as T));
        },
        reject: (error) => {
          finish(() => reject(error));
        }
      });


      if (!window.chrome?.webview?.postMessage) {
        finish(() => reject(new Error("WebView2 bridge not available")));
        return;
      }

      // Object postMessage → CoreWebView2.WebMessageAsJson is a JSON object (Quicker Headless).
      window.chrome.webview.postMessage(payload);
    });
  }
}


function abortSignalWithTimeout(ms: number): AbortSignal {
  if (typeof AbortSignal !== "undefined" && typeof AbortSignal.timeout === "function") {
    return AbortSignal.timeout(ms);
  }
  const controller = new AbortController();
  window.setTimeout(() => controller.abort(), ms);
  return controller.signal;
}

export class HttpTransport implements HostTransport {
  readonly name = "http";

  constructor(
    private readonly resolveEndpoint: () => string = getDevRpcEndpoint,
    private readonly documentId?: string
  ) {}

  async call<T>(method: string, params?: unknown): Promise<T> {
    const id = createRpcRequestId();
    const endpoint = this.resolveEndpoint();
    let response: Response;
    try {
      // An explicit id belongs to a native WebView HTTP fallback. Ordinary HTTP/Tauri
      // documents acquire a server-issued lease before creating any editor session.
      const documentId = this.documentId ?? await ensureHttpDocument(endpoint);
      const timeoutMs = rpcFetchTimeoutMs(method);
      response = await fetch(endpoint, {
        method: "POST",
        headers: { "Content-Type": "application/json; charset=utf-8" },
        body: JSON.stringify({ id, method, params, documentId }),
        signal: timeoutMs === undefined ? undefined : abortSignalWithTimeout(timeoutMs)
      });
    } catch (error) {
      const aborted =
        (error instanceof DOMException && error.name === "AbortError") ||
        (error instanceof Error && error.name === "TimeoutError");
      const httpError = new Error(
        aborted ? "无法连接 ClipHost RPC" : "无法连接 ClipHost RPC，请确认 ClipHost 已启动"
      ) as Error & { code?: string };
      httpError.code = "RPC_UNAVAILABLE";
      throw httpError;
    }

    const text = await response.text();
    if (!response.ok) {
      if (response.status === 503) {
        try {
          const msg = JSON.parse(text) as HostResponse;
          throw createHostError(msg.error?.message ?? "RPC 服务不可用", msg);
        } catch (error) {
          if (error instanceof Error && "code" in error) {
            throw error;
          }
        }
      }

      const parsedMessage = parseRpcHttpErrorMessage(text);
      const httpError = new Error(
        parsedMessage ||
          (response.status >= 500 ? "无法连接 ClipHost RPC" : `RPC HTTP ${response.status}`)
      ) as Error & { code?: string };
      if (
        response.status === 404 ||
        response.status === 500 ||
        response.status === 502 ||
        response.status === 504
      ) {
        httpError.code = "RPC_UNAVAILABLE";
      }
      throw httpError;
    }

    const msg = JSON.parse(text) as HostResponse<T>;
    if (!msg.ok) {
      throw createHostError(msg.error?.message ?? "Host error", msg);
    }

    return msg.result as T;
  }
}

export type HostTransportName = "webview" | "http";

export function resolveTransportName(): HostTransportName {
  // Tauri WebView2 always exposes chrome.webview; C# host-bridge answers it, Tauri/WRY does not
  // (object postMessage is WebMessageAsJson; WRY IPC only reads WebMessageAsString).
  // Tauri: loopback `http://127.0.0.1:{bootApiPort}/api/rpc`. C# DEBUG WebView keeps native postMessage.
  if (
    isTauriClipHost() ||
    (window as unknown as { __CLIPHOST_FORCE_HTTP_RPC__?: unknown }).__CLIPHOST_FORCE_HTTP_RPC__ === true
  ) {
    return "http";
  }

  return window.chrome?.webview?.postMessage ? "webview" : "http";
}

export function createTransport(): HostTransport {
  return resolveTransportName() === "http" ? new HttpTransport() : new WebViewTransport();
}
