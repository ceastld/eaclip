import { isTauriClipHost, readHostBootWindowLabel } from "./clipHostEnvironment";
import { getApiBase } from "./localBackendEndpoint";

/**
 * Native WebView2 `chrome.webview.postMessage` is a no-op in Tauri (nothing on the
 * CoreWebView2 host). Keep WRY IPC intact and use the host HTTP endpoints.
 */
function nativeWebViewPostMessage(): ((msg: string) => void) | undefined {
  if (typeof window === "undefined") {
    return undefined;
  }
  const post = (
    window as unknown as { chrome?: { webview?: { postMessage?: (msg: string) => void } } }
  ).chrome?.webview?.postMessage;
  if (typeof post !== "function") {
    return undefined;
  }
  if (isTauriClipHost() || (window as unknown as { __CLIPHOST_FORCE_HTTP_RPC__?: boolean }).__CLIPHOST_FORCE_HTTP_RPC__) {
    return undefined;
  }
  return post.bind(window.chrome?.webview);
}

function httpPathForKind(kind: string): string {
  switch (kind) {
    case "clipHostWindow":
      return "/clip/host-window";
    case "clipQuickPaste":
      return "/clip/quick-paste";
    case "clipToast":
      return "/clip/toast";
    case "clipSuperMenu":
      return "/clip/super-menu";
    default:
      return "/clip/chrome";
  }
}

/** Same-origin or loopback URL for a host chrome/window POST. */
export function resolveHostWebViewHttpUrl(kind: string | undefined, explicitPath?: string): string {
  const base = getApiBase();
  if (explicitPath && explicitPath.trim()) {
    const suffix = explicitPath.replace(/^\/api/, "");
    return `${base}${suffix.startsWith("/") ? suffix : `/${suffix}`}`;
  }
  return `${base}${httpPathForKind(kind ?? "")}`;
}

function readPayloadKind(payload: unknown): string {
  if (!payload || typeof payload !== "object" || !("kind" in payload)) {
    return "";
  }
  const kind = (payload as { kind?: unknown }).kind;
  return typeof kind === "string" ? kind : "";
}

/**
 * Post a host chrome / window / overlay message.
 * C# WebView2 uses `chrome.webview.postMessage`; Tauri and browser tabs use HTTP.
 */
export function postHostWebViewMessage(payload: unknown, httpFallbackPath?: string): Promise<unknown> {
  const native = nativeWebViewPostMessage();
  if (native) {
    try {
      native(JSON.stringify(payload));
      return Promise.resolve(undefined);
    } catch {
      // Fall through to HTTP when the WebView shim throws.
    }
  }

  // Unlike C#'s per-WebView receiver, HTTP alone cannot identify the sender.
  // Use the native boot label, never the current route (shared by several hosts).
  const sourceHostWindow = isTauriClipHost() ? readHostBootWindowLabel() : undefined;
  const httpPayload = sourceHostWindow && payload && typeof payload === "object"
    ? { ...payload, sourceHostWindow }
    : payload;
  const url = resolveHostWebViewHttpUrl(readPayloadKind(payload), httpFallbackPath);
  return fetch(url, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(httpPayload)
  })
    .then(async (res) => {
      if (!res.ok) {
        return undefined;
      }
      const contentType = res.headers.get("content-type") ?? "";
      if (!contentType.includes("json")) {
        return undefined;
      }
      return (await res.json()) as unknown;
    })
    .catch(() => undefined);
}
