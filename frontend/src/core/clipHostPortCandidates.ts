/** Must match `ClipHostLocalApi.DefaultPort`. Not Quicker MCP 18765. */
export const CLIP_HOST_DEFAULT_LOOPBACK_PORT = 28865;

/** Coexist Tauri host (`INTELLITOOLS_CLIPHOST_TAURI_PORT`). Outside the C# 64-port probe window. */
export const CLIP_HOST_TAURI_DEFAULT_LOOPBACK_PORT = 28965;

/** Vite same-origin prefix so the Tauri WebView does not steal C# `/api` → 28865. */
export const CLIP_HOST_TAURI_DEV_PROXY_PREFIX = "/__tauri-cliphost";

/** Quicker built-in MCP (`http://127.0.0.1:18765/mcp`). Never treat as ClipHost. */
export const QUICKER_MCP_LOOPBACK_PORT = 18765;

/** Consecutive loopback ports probed upward from the configured base (env default / backend DefaultPort). */
export const CLIP_HOST_PORT_PROBE_RANGE_SIZE = 64;

export const CLIP_HOST_HEALTH_PROBE_TIMEOUT_MS = 450;

/**
 * Returns up to {@link CLIP_HOST_PORT_PROBE_RANGE_SIZE} consecutive ports starting at `basePort`, capped at 65535.
 * Skips {@link QUICKER_MCP_LOOPBACK_PORT} so discovery never mistakes Quicker MCP for ClipHost.
 */
export function buildClipHostPortCandidatesFromBase(basePort: number): number[] {
  const start =
    Number.isFinite(basePort) && basePort >= 1 && basePort <= 65535
      ? Math.floor(basePort)
      : CLIP_HOST_DEFAULT_LOOPBACK_PORT;
  const out: number[] = [];
  for (let i = 0; out.length < CLIP_HOST_PORT_PROBE_RANGE_SIZE && start + i <= 65535; i++) {
    const port = start + i;
    if (port === QUICKER_MCP_LOOPBACK_PORT) {
      continue;
    }
    out.push(port);
  }
  return out;
}
