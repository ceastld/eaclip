import {
  CLIP_HOST_HEALTH_PROBE_TIMEOUT_MS,
  buildClipHostPortCandidatesFromBase
} from "./clipHostPortCandidates";
import { isTauriClipHost } from "./clipHostEnvironment";
import {
  getConfiguredFallbackApiPort,
  getLocalApiPortForProduction,
  getSameOriginApiRoot,
  shouldUseSameOriginApi
} from "./localBackendEndpoint";

/** Must match `ClipHostLoopbackPortRegistry.HealthServiceId` on the backend. */
export const CLIPHOST_HEALTH_SERVICE_ID = "intellitools-cliphost";

/** Coexist Tauri host. Accepted in the Tauri WebView or when `INTELLITOOLS_HOST_BACKEND=tauri`. */
export const CLIPHOST_TAURI_HEALTH_SERVICE_ID = "intellitools-cliphost-tauri";

function acceptedHealthServiceIds(): string[] {
  const backend = (import.meta.env.INTELLITOOLS_HOST_BACKEND ?? "").toString().trim().toLowerCase();
  if (backend === "tauri" || isTauriClipHost()) {
    return [CLIPHOST_TAURI_HEALTH_SERVICE_ID];
  }
  return [CLIPHOST_HEALTH_SERVICE_ID];
}

/** Must match `clipHostPortProbeDevPath` in vite.config.ts (Node-side probe avoids Chrome PNA on loopback). */
const VITE_DEV_CLIPHOST_PORT_PROBE_PATH = "/__ceadev/cliphost-port-probe";

function mergeProbeAbortSignal(parent: AbortSignal | undefined): AbortSignal {
  const deadline = AbortSignal.timeout(CLIP_HOST_HEALTH_PROBE_TIMEOUT_MS);
  if (!parent) {
    return deadline;
  }
  if (parent.aborted) {
    return parent;
  }
  const merged = new AbortController();
  const onAbort = (): void => {
    merged.abort();
  };
  parent.addEventListener("abort", onAbort, { once: true });
  deadline.addEventListener("abort", onAbort, { once: true });
  return merged.signal;
}

export function buildClipHostPortCandidates(): number[] {
  return buildClipHostPortCandidatesFromBase(getConfiguredFallbackApiPort());
}

export function isClipHostHealthPayload(body: unknown): body is {
  ok: true;
  service?: string;
  apiPort?: number;
} {
  if (typeof body !== "object" || body === null) {
    return false;
  }
  const record = body as { ok?: unknown; service?: unknown };
  return (
    record.ok === true &&
    typeof record.service === "string" &&
    acceptedHealthServiceIds().includes(record.service)
  );
}

async function probeClipHostHealthBrowser(port: number, signal?: AbortSignal): Promise<number | null> {
  try {
    const url = shouldUseSameOriginApi()
      ? `${getSameOriginApiRoot()}/health`
      : `http://127.0.0.1:${port}/api/health`;
    const response = await fetch(url, {
      method: "GET",
      cache: "no-store",
      signal: mergeProbeAbortSignal(signal)
    });
    if (!response.ok) {
      return null;
    }
    const body: unknown = await response.json();
    if (!isClipHostHealthPayload(body)) {
      return null;
    }
    const apiPort = typeof body.apiPort === "number" && Number.isFinite(body.apiPort) ? body.apiPort : port;
    return apiPort >= 1 && apiPort <= 65535 ? Math.floor(apiPort) : port;
  } catch {
    return null;
  }
}

async function discoverClipHostApiPortsBrowser(signal?: AbortSignal): Promise<number[]> {
  const candidates = buildClipHostPortCandidates();
  const outcomes = await Promise.all(
    candidates.map(async (port) => ((await probeClipHostHealthBrowser(port, signal)) !== null ? port : null))
  );
  return outcomes.filter((p): p is number => p !== null);
}

function parsePortList(raw: unknown): number[] {
  if (!Array.isArray(raw)) {
    return [];
  }
  return raw.filter((p): p is number => typeof p === "number" && p >= 1 && p <= 65535);
}

function parseDevProbeResponse(body: unknown): number[] {
  if (typeof body !== "object" || body === null) {
    return [];
  }
  const record = body as { ports?: unknown; tauriPorts?: unknown };
  const wantTauri =
    isTauriClipHost() ||
    (import.meta.env.INTELLITOOLS_HOST_BACKEND ?? "").toString().trim().toLowerCase() === "tauri";
  if (wantTauri) {
    const tauriPorts = parsePortList(record.tauriPorts);
    if (tauriPorts.length > 0) {
      return tauriPorts;
    }
  }
  return parsePortList(record.ports);
}

/**
 * Loopback ports where ClipHost responds to GET /api/health with the ClipHost service marker.
 * In Vite dev, uses same-origin Node probe (see vite.config) so Chrome Private Network Access does not block discovery.
 */
export async function discoverClipHostApiPorts(signal?: AbortSignal): Promise<number[]> {
  if (shouldUseSameOriginApi() && !import.meta.env.DEV) {
    const port = await probeClipHostHealthBrowser(getLocalApiPortForProduction(), signal);
    return port !== null ? [port] : [];
  }

  if (import.meta.env.DEV) {
    try {
      const response = await fetch(VITE_DEV_CLIPHOST_PORT_PROBE_PATH, {
        method: "GET",
        cache: "no-store",
        signal
      });
      if (response.ok) {
        const ports = parseDevProbeResponse(await response.json());
        if (ports.length > 0) {
          return ports;
        }
      }
    } catch {
      // Fall through to browser probe.
    }
  }
  return discoverClipHostApiPortsBrowser(signal);
}

/**
 * Resolve the live ClipHost loopback port, ignoring stale defaults and non-ClipHost listeners (e.g. Quicker MCP).
 */
export async function resolveAuthoritativeClipHostApiPort(options?: {
  preferredPort?: number;
  signal?: AbortSignal;
}): Promise<number | null> {
  const preferred = options?.preferredPort ?? getLocalApiPortForProduction();
  const verifiedPreferred = await probeClipHostHealthBrowser(preferred, options?.signal);
  if (verifiedPreferred !== null) {
    return verifiedPreferred;
  }

  const discovered = await discoverClipHostApiPorts(options?.signal);
  if (discovered.length === 0) {
    return null;
  }

  if (discovered.includes(preferred)) {
    return preferred;
  }

  return discovered[0] ?? null;
}
