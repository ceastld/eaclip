import { isClipHostWebView, isTauriClipHost, readHostBootApiPort } from "./clipHostEnvironment";
import {
  CLIP_HOST_DEFAULT_LOOPBACK_PORT,
  CLIP_HOST_TAURI_DEFAULT_LOOPBACK_PORT,
  CLIP_HOST_TAURI_DEV_PROXY_PREFIX
} from "./clipHostPortCandidates";

const SESSION_PORT_KEY = "intellitools.localApiPort";
const WINDOW_PORT_KEY = "__INTELLITOOLS_LOCAL_API_PORT";
const DEV_PORT_OVERRIDE_KEY = "intellitools.devApiPort";

/** Fired after dev port override is written to sessionStorage so SPA can reconnect to the new backend. */
export const devApiPortOverrideChangedEventName = "cea-dev-api-port-override-changed";

/** Fired when host.ping or boot injection updates the loopback API port (image/icon HTTP URLs must refresh). */
export const localApiPortSyncedEventName = "cea-local-api-port-synced";

const localApiPortListeners = new Set<() => void>();

/** Subscribe to loopback port changes (for React useSyncExternalStore). */
export function subscribeLocalApiPortChanges(listener: () => void): () => void {
  localApiPortListeners.add(listener);
  return () => {
    localApiPortListeners.delete(listener);
  };
}

function notifyLocalApiPortChanged(): void {
  if (typeof window !== "undefined") {
    window.dispatchEvent(new Event(localApiPortSyncedEventName));
  }
  for (const listener of localApiPortListeners) {
    listener();
  }
}

/**
 * DEV Tauri WebView2 loads Vite `:5280`. Cross-origin `fetch(http://127.0.0.1:28965)`
 * is blocked by Chromium Private Network Access / WebView2 even when loopback CORS
 * is `*`, which leaves the clipboard list at 总数: 0. Same-origin `/__tauri-cliphost`
 * is proxied to the Tauri host and does not steal C# `/api` → `:28865`.
 */
function useTauriViteDevProxy(): boolean {
  return import.meta.env.DEV && isTauriClipHost();
}

/** Same-origin `/api` root. Tauri+Vite uses a dedicated prefix so C# `:28865` is not stolen. */
export function getSameOriginApiRoot(): string {
  if (useTauriViteDevProxy()) {
    return `${CLIP_HOST_TAURI_DEV_PROXY_PREFIX}/api`;
  }
  return "/api";
}

/** Loopback origin for the coexist Tauri host. DEV Vite uses a same-origin prefix instead. */
function tauriLoopbackOrigin(): string | null {
  if (!isTauriClipHost() || useTauriViteDevProxy()) {
    return null;
  }
  const port = readHostBootApiPort() ?? CLIP_HOST_TAURI_DEFAULT_LOOPBACK_PORT;
  return `http://127.0.0.1:${port}`;
}

/** True when HTTP API calls should stay on the page origin (Vite proxy or Release loopback SPA). */
export function shouldUseSameOriginApi(): boolean {
  if (useTauriViteDevProxy()) {
    return true;
  }
  if (isTauriClipHost()) {
    // Bundled Tauri pages live on tauri.localhost, which serves assets, not /api.
    return false;
  }
  if (import.meta.env.DEV) {
    return readDevApiPortOverride() === null;
  }
  return isClipHostWebView();
}

/** Rewrite loopback media URLs when sessionStorage still points at a stale dev default port. */
export function rewriteLoopbackApiUrl(url: string, port = getLocalApiPortForProduction()): string {
  if (!url || url.startsWith("/")) {
    return url;
  }
  try {
    const parsed = new URL(url);
    const isLoopback = parsed.hostname === "127.0.0.1" || parsed.hostname === "localhost";
    if (shouldUseSameOriginApi() && (isLoopback || parsed.pathname.startsWith("/api"))) {
      const prefix = useTauriViteDevProxy() ? CLIP_HOST_TAURI_DEV_PROXY_PREFIX : "";
      return `${prefix}${parsed.pathname}${parsed.search}${parsed.hash}`;
    }
    if (!isLoopback) {
      return url;
    }
    parsed.hostname = "127.0.0.1";
    parsed.port = String(port);
    return parsed.toString();
  } catch {
    return url;
  }
}

function readDevApiPortOverride(): number | null {
  if (!import.meta.env.DEV || typeof window === "undefined") {
    return null;
  }
  try {
    return parsePort(sessionStorage.getItem(DEV_PORT_OVERRIDE_KEY));
  } catch {
    return null;
  }
}

/** True when dev UI applied a non-default backend port (requests bypass Vite proxy). */
export function isDevApiPortOverrideActive(): boolean {
  return readDevApiPortOverride() !== null;
}

/** Matches ClipHostBridgePorts.DefaultRpcPortOffset in IntelliTools.ClipHost. */
export const CLIPHOST_RPC_PORT_OFFSET = 1;

/** Default when no query param / session / Vite env override (matches ClipHostLocalApi.DefaultPort). */
const FALLBACK_PORT = Number.parseInt(
  import.meta.env.INTELLITOOLS_LOCAL_API_PORT ??
    import.meta.env.VITE_INTELLITOOLS_LOCAL_API_PORT ??
    String(CLIP_HOST_DEFAULT_LOOPBACK_PORT),
  10
);

/** Env/Vite-configured default API port (dev toolbar health probes use this as scan center). */
export function getConfiguredFallbackApiPort(): number {
  return Number.isFinite(FALLBACK_PORT) && FALLBACK_PORT >= 1 && FALLBACK_PORT <= 65535
    ? FALLBACK_PORT
    : CLIP_HOST_DEFAULT_LOOPBACK_PORT;
}

/** Active dev-only sessionStorage port override, if any. */
export function getDevApiPortOverride(): number | null {
  return readDevApiPortOverride();
}

function parsePort(raw: string | null): number | null {
  if (raw === null || raw === "") {
    return null;
  }
  const n = Number.parseInt(raw, 10);
  if (!Number.isFinite(n) || n < 1 || n > 65535) {
    return null;
  }
  return n;
}

function readInjectedPortFromWindow(): number | null {
  if (typeof window === "undefined") {
    return null;
  }
  const fromBoot = readHostBootApiPort();
  if (fromBoot !== null) {
    return fromBoot;
  }
  const raw = (window as typeof window & { [WINDOW_PORT_KEY]?: unknown })[WINDOW_PORT_KEY];
  if (typeof raw === "number" && Number.isFinite(raw)) {
    return parsePort(String(raw));
  }
  if (typeof raw === "string") {
    return parsePort(raw);
  }
  return null;
}

/** Call on module load so SPA navigations that drop the query string still see the port. */
function persistBackendPortFromUrl(): void {
  if (typeof window === "undefined") {
    return;
  }
  const fromQuery = parsePort(new URLSearchParams(window.location.search).get("apiPort"));
  if (fromQuery !== null) {
    try {
      sessionStorage.setItem(SESSION_PORT_KEY, String(fromQuery));
    } catch {
      // Storage may be unavailable; getLocalApiPortForProduction still reads URL when present.
    }
  }
}

persistBackendPortFromUrl();

/** Prefer WebView-injected port and mirror it to sessionStorage for reload/navigation stability. */
function persistInjectedPortFromWindow(): void {
  const injected = readInjectedPortFromWindow();
  if (injected === null) {
    return;
  }
  try {
    sessionStorage.setItem(SESSION_PORT_KEY, String(injected));
  } catch {
    // ignore
  }
}

persistInjectedPortFromWindow();

export function getLocalApiPortForProduction(): number {
  if (import.meta.env.DEV) {
    const override = readDevApiPortOverride();
    if (override !== null) {
      return override;
    }
    if (isTauriClipHost()) {
      return readHostBootApiPort() ?? CLIP_HOST_TAURI_DEFAULT_LOOPBACK_PORT;
    }
    return Number.isFinite(FALLBACK_PORT) && FALLBACK_PORT >= 1 && FALLBACK_PORT <= 65535
      ? FALLBACK_PORT
      : CLIP_HOST_DEFAULT_LOOPBACK_PORT;
  }
  if (typeof window === "undefined") {
    return Number.isFinite(FALLBACK_PORT) ? FALLBACK_PORT : CLIP_HOST_DEFAULT_LOOPBACK_PORT;
  }
  try {
    const injected = readInjectedPortFromWindow();
    if (injected !== null) {
      return injected;
    }
    const stored = parsePort(sessionStorage.getItem(SESSION_PORT_KEY));
    if (stored !== null) {
      return stored;
    }
  } catch {
    // ignore
  }
  const fromQuery = parsePort(new URLSearchParams(window.location.search).get("apiPort"));
  if (fromQuery !== null) {
    return fromQuery;
  }
  return Number.isFinite(FALLBACK_PORT) ? FALLBACK_PORT : CLIP_HOST_DEFAULT_LOOPBACK_PORT;
}

export function resolveDevRpcPort(apiListenPort: number): number {
  const normalized =
    Number.isFinite(apiListenPort) && apiListenPort >= 1 && apiListenPort <= 65535
      ? Math.floor(apiListenPort)
      : getConfiguredFallbackApiPort();
  const derived = normalized + CLIPHOST_RPC_PORT_OFFSET;
  return derived >= 1 && derived <= 65535
    ? derived
    : getConfiguredFallbackApiPort() + CLIPHOST_RPC_PORT_OFFSET;
}

/** Debug HTTP RPC ingress (`POST /api/rpc`). Uses Vite proxy unless Tauri or a port override is active. */
export function getDevRpcEndpoint(): string {
  // Never `http://127.0.0.1:28965` from Vite `:5280`: WebView2 Private Network Access
  // blocks it and ClipboardPage's 800ms poll discards the 8s timeout (总数: 0, no error).
  if (useTauriViteDevProxy()) {
    return `${getSameOriginApiRoot()}/rpc`;
  }
  const tauriOrigin = tauriLoopbackOrigin();
  if (tauriOrigin) {
    return `${tauriOrigin}/api/rpc`;
  }
  if (!import.meta.env.DEV) {
    return "/api/rpc";
  }
  const devOverride = readDevApiPortOverride();
  if (devOverride !== null) {
    return `http://127.0.0.1:${devOverride}/api/rpc`;
  }
  return `${getSameOriginApiRoot()}/rpc`;
}

/** Debug SSE push stream paired with {@link getDevRpcEndpoint}. */
export function getDevRpcEventsEndpoint(): string {
  if (useTauriViteDevProxy()) {
    return `${getSameOriginApiRoot()}/events`;
  }
  const tauriOrigin = tauriLoopbackOrigin();
  if (tauriOrigin) {
    return `${tauriOrigin}/api/events`;
  }
  if (!import.meta.env.DEV) {
    return "/api/events";
  }
  const devOverride = readDevApiPortOverride();
  if (devOverride !== null) {
    return `http://127.0.0.1:${devOverride}/api/events`;
  }
  return `${getSameOriginApiRoot()}/events`;
}

export function getApiBase(): string {
  // Release WebView (loopback SPA) and default Vite dev: same-origin `/api`.
  // DEV Tauri must stay on `/__tauri-cliphost` (not absolute :28965) so WebView2 PNA
  // does not black-hole the clipboard list.
  if (useTauriViteDevProxy()) {
    return getSameOriginApiRoot();
  }
  const tauriOrigin = tauriLoopbackOrigin();
  if (tauriOrigin) {
    return `${tauriOrigin}/api`;
  }
  if (shouldUseSameOriginApi()) {
    return getSameOriginApiRoot();
  }
  if (import.meta.env.DEV) {
    const devOverride = readDevApiPortOverride();
    if (devOverride !== null) {
      return `http://127.0.0.1:${devOverride}/api`;
    }
    return getSameOriginApiRoot();
  }
  const port = getLocalApiPortForProduction();
  return `http://127.0.0.1:${port}/api`;
}

export function getLocalWebSocketUrl(clipSessionQuery: string): string {
  if (useTauriViteDevProxy() && typeof window !== "undefined") {
    const wsScheme = window.location.protocol === "https:" ? "wss" : "ws";
    return `${wsScheme}://${window.location.host}${CLIP_HOST_TAURI_DEV_PROXY_PREFIX}/intellitools/ws/${clipSessionQuery}`;
  }
  const tauriOrigin = tauriLoopbackOrigin();
  if (tauriOrigin) {
    return `${tauriOrigin.replace(/^http/i, "ws")}/intellitools/ws/${clipSessionQuery}`;
  }
  // Dev: same-origin via Vite proxy unless a dev port override is active (then match production-style loopback URL).
  if (import.meta.env.DEV && typeof window !== "undefined") {
    const devOverride = readDevApiPortOverride();
    if (devOverride !== null) {
      return `ws://127.0.0.1:${devOverride}/intellitools/ws/${clipSessionQuery}`;
    }
    const wsScheme = window.location.protocol === "https:" ? "wss" : "ws";
    return `${wsScheme}://${window.location.host}/intellitools/ws/${clipSessionQuery}`;
  }
  const port = getLocalApiPortForProduction();
  return `ws://127.0.0.1:${port}/intellitools/ws/${clipSessionQuery}`;
}

export function formatProdBackendUnreachableMessage(): string {
  const port = getLocalApiPortForProduction();
  return `后端 API 不可达（127.0.0.1:${port}），请确认 ClipHost 已启动或检查端口配置。`;
}

/** Authoritative loopback API port from host.ping — keeps HTTP helpers aligned with WebView bridge. */
export function syncLocalApiPortFromHost(apiPort: number): void {
  const normalized = parsePort(String(apiPort));
  if (normalized === null || typeof window === "undefined") {
    return;
  }
  const previous = getLocalApiPortForProduction();
  (window as typeof window & { [WINDOW_PORT_KEY]?: number })[WINDOW_PORT_KEY] = normalized;
  try {
    sessionStorage.setItem(SESSION_PORT_KEY, String(normalized));
  } catch {
    // ignore
  }
  if (previous !== normalized) {
    notifyLocalApiPortChanged();
  }
}

export function setDevApiPortOverride(port: number | null): void {
  if (!import.meta.env.DEV || typeof window === "undefined") {
    return;
  }
  try {
    if (port === null) {
      sessionStorage.removeItem(DEV_PORT_OVERRIDE_KEY);
    } else {
      const normalized = parsePort(String(port));
      if (normalized === null) {
        return;
      }
      sessionStorage.setItem(DEV_PORT_OVERRIDE_KEY, String(normalized));
    }
  } catch {
    return;
  }
  window.dispatchEvent(new Event(devApiPortOverrideChangedEventName));
}
