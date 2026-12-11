import { CLIP_HOST_TAURI_DEFAULT_LOOPBACK_PORT } from "./clipHostPortCandidates";

type ClipHostHostBoot = {
  apiPort?: number;
  sourceWindowHandle?: string;
  sourceWindowLabel?: string;
  initialSpaRoute?: string | null;
  hostKind?: string;
};

type ClipHostBootWindow = Window & {
  __INTELLITOOLS_HOST_BOOT__?: ClipHostHostBoot;
  __INTELLITOOLS_LOCAL_API_PORT?: number;
  __INTELLITOOLS_SOURCE_WINDOW_HANDLE?: string;
  __INTELLITOOLS_INITIAL_SPA_ROUTE?: string | null;
};

function readHostBoot(): ClipHostHostBoot | null {
  if (typeof window === "undefined") {
    return null;
  }
  const boot = (window as ClipHostBootWindow).__INTELLITOOLS_HOST_BOOT__;
  return boot && typeof boot === "object" ? boot : null;
}

/** Native host identity stays stable when the SPA navigates to a shared route. */
export function readHostBootWindowLabel(): string | undefined {
  const label = readHostBoot()?.sourceWindowLabel;
  return typeof label === "string" && label.length > 0 ? label : undefined;
}

/** Host-injected loopback API port (Quicker-style `__INTELLITOOLS_HOST_BOOT__`, then flat key). */
export function readHostBootApiPort(): number | null {
  if (typeof window === "undefined") {
    return null;
  }
  const fromBoot = readHostBoot()?.apiPort;
  if (typeof fromBoot === "number" && Number.isFinite(fromBoot) && fromBoot >= 1 && fromBoot <= 65535) {
    return Math.floor(fromBoot);
  }
  const flat = (window as ClipHostBootWindow).__INTELLITOOLS_LOCAL_API_PORT;
  if (typeof flat === "number" && Number.isFinite(flat) && flat >= 1 && flat <= 65535) {
    return Math.floor(flat);
  }
  return null;
}

const TAURI_HOST_KIND_STORAGE_KEY = "cliphost-host-kind";

function wryIpcPostMessageExists(): boolean {
  // WRY (Tauri) document-start script: `window.ipc.postMessage`. C# ClipHost does not inject this.
  const ipc = (window as unknown as { ipc?: { postMessage?: unknown } }).ipc;
  return typeof ipc?.postMessage === "function";
}

function readStickyTauriHostKind(): boolean {
  if (typeof document !== "undefined" && document.documentElement.getAttribute("data-cliphost-host") === "tauri") {
    return true;
  }
  try {
    return sessionStorage.getItem(TAURI_HOST_KIND_STORAGE_KEY) === "tauri";
  } catch {
    return false;
  }
}

function persistTauriHostKind(): void {
  if (typeof document !== "undefined") {
    try {
      document.documentElement.classList.add("clip-host-tauri");
      document.documentElement.setAttribute("data-cliphost-host", "tauri");
    } catch {
      // ignore
    }
  }
  try {
    sessionStorage.setItem(TAURI_HOST_KIND_STORAGE_KEY, "tauri");
  } catch {
    // ignore
  }
  // Native boot scripts may pin this flag as a non-writable property. Detection
  // runs in strict ES modules, where even assigning the same value would throw.
  const hostWindow = window as unknown as { __CLIPHOST_FORCE_HTTP_RPC__?: boolean };
  if (hostWindow.__CLIPHOST_FORCE_HTTP_RPC__ !== true) {
    try {
      hostWindow.__CLIPHOST_FORCE_HTTP_RPC__ = true;
    } catch {
      // The injected host identity remains authoritative when flags are read-only.
    }
  }
}

/** Native WebView2 `postMessage` never answers in Tauri/WRY; pin HTTP RPC for the rest of the session. */
export function forceTauriHttpRpc(): void {
  persistTauriHostKind();
}

/** True when the SPA runs in the coexist Tauri ClipHost (injected boot + `__TAURI_INTERNALS__`). */
export function isTauriClipHost(): boolean {
  if (typeof window === "undefined") {
    return false;
  }
  if (readStickyTauriHostKind()) {
    persistTauriHostKind();
    return true;
  }
  if ((window as unknown as { __CLIPHOST_FORCE_HTTP_RPC__?: unknown }).__CLIPHOST_FORCE_HTTP_RPC__ === true) {
    persistTauriHostKind();
    return true;
  }
  const kind = readHostBoot()?.hostKind;
  if (typeof kind === "string" && kind.trim().toLowerCase() === "tauri") {
    persistTauriHostKind();
    return true;
  }
  // C# ClipHost stays on :28865. Boot apiPort 28965 is the coexist Tauri host even if
  // hostKind / __TAURI__ are missing (native WebView2 can overwrite document-start).
  if (readHostBootApiPort() === CLIP_HOST_TAURI_DEFAULT_LOOPBACK_PORT) {
    persistTauriHostKind();
    return true;
  }
  if (typeof document !== "undefined" && document.documentElement.classList.contains("clip-host-tauri")) {
    persistTauriHostKind();
    return true;
  }
  if (wryIpcPostMessageExists()) {
    persistTauriHostKind();
    return true;
  }
  try {
    if (typeof navigator !== "undefined" && /Tauri/i.test(navigator.userAgent)) {
      persistTauriHostKind();
      return true;
    }
  } catch {
    // ignore
  }
  const w = window as unknown as {
    __TAURI_INTERNALS__?: { invoke?: unknown };
    __TAURI__?: unknown;
  };
  // Do not require `.invoke`: isolation / early boot may expose the object first.
  // Native WebView2 always has `chrome.webview.postMessage`; Tauri does not answer it
  // (WRY IPC expects a string). Using that transport hangs and leaves 总数: 0.
  if (w.__TAURI_INTERNALS__ != null || w.__TAURI__ != null) {
    persistTauriHostKind();
    return true;
  }
  return false;
}

/** True when the SPA runs inside ClipHost WebView2 (not a standalone browser tab). */
export function isClipHostWebView(): boolean {
  const chrome = (window as unknown as { chrome?: { webview?: unknown } }).chrome;
  if (chrome?.webview != null) {
    return true;
  }

  // ClipHost injects this via AddScriptToExecuteOnDocumentCreated before the SPA boots
  // (including when the WebView loads the Vite dev server during DEBUG builds).
  return readHostBootApiPort() !== null;
}

/** Host-injected first route (toast/quick-paste overlay). `/index.html` must not steal this. */
export function getInitialSpaRoute(): string | null {
  const route =
    readHostBoot()?.initialSpaRoute ?? (window as ClipHostBootWindow).__INTELLITOOLS_INITIAL_SPA_ROUTE;
  if (typeof route !== "string") {
    return null;
  }

  const trimmed = route.trim();
  return trimmed.startsWith("/") && !trimmed.startsWith("//") ? trimmed : null;
}

const CLIP_HOST_CHROME_MOCK_STORAGE_KEY = "clip-host-mock-chrome";

/**
 * DEV-only: preview ClipHost HTML title bar in a normal browser tab.
 * Enable via `?clipHostChrome=1` or `localStorage.setItem('clip-host-mock-chrome','1')`.
 */
export function isClipHostTitleBarMockEnabled(): boolean {
  if (!import.meta.env.DEV) {
    return false;
  }

  try {
    const params = new URLSearchParams(window.location.search);
    if (params.get("clipHostChrome") === "1") {
      return true;
    }

    return window.localStorage.getItem(CLIP_HOST_CHROME_MOCK_STORAGE_KEY) === "1";
  } catch {
    return false;
  }
}

/** Real WebView2 host or DEV mock — use host-webview shell + {@link ClipHostTitleBar}. */
export function isClipHostHostShell(): boolean {
  return isClipHostWebView() || isClipHostTitleBarMockEnabled();
}

/**
 * Show {@link ClipHostTitleBar}: always in WebView2; in DEV browser tabs by default (preview under debug bar).
 */
export function isClipHostTitleBarVisible(): boolean {
  return isClipHostWebView() || import.meta.env.DEV;
}

/**
 * DEV browser tab only: left dev sidebar + mock title bar chrome.
 * WebView (prod or dev-server) and release builds use the real host shell.
 */
export function isDevPreviewShellEnabled(inWebView = isClipHostWebView()): boolean {
  return import.meta.env.DEV && !inWebView;
}

/** DEV browser tab: title bar is a visual preview (no native host chrome). */
export function isClipHostTitleBarDevPreview(inWebView = isClipHostWebView()): boolean {
  return isDevPreviewShellEnabled(inWebView);
}
