import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig, loadEnv } from "vite";
import {
  CLIP_HOST_DEFAULT_LOOPBACK_PORT,
  CLIP_HOST_HEALTH_PROBE_TIMEOUT_MS,
  CLIP_HOST_TAURI_DEFAULT_LOOPBACK_PORT,
  CLIP_HOST_TAURI_DEV_PROXY_PREFIX,
  buildClipHostPortCandidatesFromBase
} from "./src/core/clipHostPortCandidates";
import react from "@vitejs/plugin-react";
import mdx from "@mdx-js/rollup";
import remarkGfm from "remark-gfm";

const __dirname = path.dirname(fileURLToPath(import.meta.url));

/** Written when the dev server listens; ClipHost DEBUG reads this first to avoid slow multi-port HTTP probes. */
const intellitoolsViteDevPortStampPath = path.join(__dirname, ".intellitools-vite-dev.port");

/** Same-origin dev helper: browser cannot reliably fetch loopback (Chrome PNA); Node probes here. */
const clipHostPortProbeDevPath = "/__ceadev/cliphost-port-probe";

/** Vite's default proxy error is an empty HTTP 500 ("RPC HTTP 500" in the SPA). */
function attachClipHostProxyErrorHandler(proxy: {
  on: (event: "error", listener: (err: Error, req: unknown, res: unknown) => void) => void;
}): void {
  proxy.on("error", (_err, _req, res) => {
    const socket = res as {
      headersSent?: boolean;
      writeHead?: (code: number, headers: Record<string, string>) => void;
      end?: (body: string) => void;
    };
    if (
      !socket ||
      socket.headersSent ||
      typeof socket.writeHead !== "function" ||
      typeof socket.end !== "function"
    ) {
      return;
    }
    try {
      socket.writeHead(502, { "Content-Type": "application/json; charset=utf-8" });
      socket.end(
        JSON.stringify({
          ok: false,
          error: { code: "RPC_UNAVAILABLE", message: "无法连接 ClipHost RPC" }
        })
      );
    } catch {
      // SSE / upgraded sockets may not accept writeHead.
    }
  });
}

const clipHostHealthServiceId = "intellitools-cliphost";
const clipHostTauriHealthServiceId = "intellitools-cliphost-tauri";

function probeClipHostHealthPort(
  port: number,
  timeoutMs: number,
  acceptedServiceId: string = clipHostHealthServiceId
): Promise<boolean> {
  return new Promise((resolve) => {
    let settled = false;
    const finish = (ok: boolean): void => {
      if (settled) {
        return;
      }
      settled = true;
      clearTimeout(timer);
      resolve(ok);
    };
    const req = http.get(`http://127.0.0.1:${port}/api/health`, (res) => {
      const chunks: Buffer[] = [];
      res.on("data", (chunk: Buffer) => {
        chunks.push(chunk);
      });
      res.on("end", () => {
        const code = res.statusCode ?? 0;
        if (code < 200 || code >= 300) {
          finish(false);
          return;
        }
        try {
          const body = JSON.parse(Buffer.concat(chunks).toString("utf8")) as {
            ok?: unknown;
            service?: unknown;
          };
          finish(body.ok === true && body.service === acceptedServiceId);
        } catch {
          finish(false);
        }
      });
    });
    req.on("error", () => finish(false));
    const timer = setTimeout(() => {
      req.destroy();
      finish(false);
    }, timeoutMs);
  });
}

export default defineConfig(({ mode }) => {
  const env = loadEnv(mode, __dirname, "");
  const devBackendPort = env.INTELLITOOLS_LOCAL_API_PORT?.trim() || String(CLIP_HOST_DEFAULT_LOOPBACK_PORT);
  const devBackendTarget = `http://127.0.0.1:${devBackendPort}`;
  const tauriBackendPortRaw = env.INTELLITOOLS_CLIPHOST_TAURI_PORT?.trim() || String(CLIP_HOST_TAURI_DEFAULT_LOOPBACK_PORT);
  const tauriBackendPort = Number.parseInt(tauriBackendPortRaw, 10);
  const tauriBackendTarget = `http://127.0.0.1:${
    Number.isFinite(tauriBackendPort) && tauriBackendPort >= 1 && tauriBackendPort <= 65535
      ? tauriBackendPort
      : CLIP_HOST_TAURI_DEFAULT_LOOPBACK_PORT
  }`;
  const rewriteTauriDevProxy = (path: string): string =>
    path.replace(new RegExp(`^${CLIP_HOST_TAURI_DEV_PROXY_PREFIX}`), "") || "/";

  return {
    envPrefix: ["VITE_", "INTELLITOOLS_"],
    resolve: {
      alias: {
        "@repo-about": path.resolve(__dirname, "../packaging/about")
      }
    },
    plugins: [
      {
        name: "intellitools-cliphost-port-probe-dev",
        enforce: "pre",
        configureServer(server) {
          server.middlewares.use((req, res, next) => {
            if (req.method !== "GET") {
              next();
              return;
            }
            const urlPath = req.url?.split("?")[0] ?? "";
            if (urlPath !== clipHostPortProbeDevPath) {
              next();
              return;
            }
            const primary = Number.parseInt(devBackendPort, 10);
            const p0 = Number.isFinite(primary) && primary >= 1 && primary <= 65535 ? primary : CLIP_HOST_DEFAULT_LOOPBACK_PORT;
            const candidates = buildClipHostPortCandidatesFromBase(p0);
            const tauriCandidates = buildClipHostPortCandidatesFromBase(CLIP_HOST_TAURI_DEFAULT_LOOPBACK_PORT);
            void (async () => {
              const [csharpOutcomes, tauriOutcomes] = await Promise.all([
                Promise.all(
                  candidates.map(async (port) =>
                    (await probeClipHostHealthPort(port, CLIP_HOST_HEALTH_PROBE_TIMEOUT_MS, clipHostHealthServiceId))
                      ? port
                      : null
                  )
                ),
                Promise.all(
                  tauriCandidates.map(async (port) =>
                    (await probeClipHostHealthPort(
                      port,
                      CLIP_HOST_HEALTH_PROBE_TIMEOUT_MS,
                      clipHostTauriHealthServiceId
                    ))
                      ? port
                      : null
                  )
                )
              ]);
              const ports = csharpOutcomes.filter((x): x is number => x !== null);
              const tauriPorts = tauriOutcomes.filter((x): x is number => x !== null);
              res.setHeader("Content-Type", "application/json; charset=utf-8");
              res.end(JSON.stringify({ ports, tauriPorts }));
            })().catch(() => {
              res.statusCode = 500;
              res.setHeader("Content-Type", "application/json; charset=utf-8");
              res.end(JSON.stringify({ ports: [] as number[], tauriPorts: [] as number[] }));
            });
          });
        }
      },
      {
        name: "intellitools-vite-dev-port-stamp",
        configureServer(server) {
          const httpServer = server.httpServer;
          if (!httpServer) {
            return;
          }
          httpServer.once("listening", () => {
            try {
              const addr = httpServer.address();
              if (
                addr &&
                typeof addr === "object" &&
                "port" in addr &&
                typeof (addr as { port?: unknown }).port === "number"
              ) {
                fs.writeFileSync(
                  intellitoolsViteDevPortStampPath,
                  `${(addr as { port: number }).port}\n`,
                  "utf8"
                );
              }
            } catch {
              // Ignore stamp write failures (read-only tree, etc.).
            }
          });
          httpServer.on("close", () => {
            try {
              if (fs.existsSync(intellitoolsViteDevPortStampPath)) {
                fs.unlinkSync(intellitoolsViteDevPortStampPath);
              }
            } catch {
              // Ignore.
            }
          });
        }
      },
      { enforce: "pre", ...mdx({ remarkPlugins: [remarkGfm] }) },
      react()
    ],
    server: {
      // Bind IPv4 explicitly so ClipHost dev probes (127.0.0.1) and Vite proxy stay aligned.
      // Prefer 5280 so we do not fight other Vite apps on 5173/5174. If busy, increment — never steal the port.
      host: "127.0.0.1",
      port: 5280,
      strictPort: false,
      proxy: {
        [`${CLIP_HOST_TAURI_DEV_PROXY_PREFIX}/api/rpc`]: {
          target: tauriBackendTarget,
          changeOrigin: true,
          timeout: 30_000,
          rewrite: rewriteTauriDevProxy,
          configure: attachClipHostProxyErrorHandler
        },
        [`${CLIP_HOST_TAURI_DEV_PROXY_PREFIX}/api/events`]: {
          target: tauriBackendTarget,
          changeOrigin: true,
          timeout: 0,
          rewrite: rewriteTauriDevProxy,
          configure: attachClipHostProxyErrorHandler
        },
        [CLIP_HOST_TAURI_DEV_PROXY_PREFIX]: {
          target: tauriBackendTarget,
          changeOrigin: true,
          ws: true,
          rewrite: rewriteTauriDevProxy,
          configure: attachClipHostProxyErrorHandler
        },
        "/api/rpc": {
          target: devBackendTarget,
          changeOrigin: true,
          timeout: 30_000,
          configure: attachClipHostProxyErrorHandler
        },
        "/api/events": {
          target: devBackendTarget,
          changeOrigin: true,
          timeout: 0,
          configure: attachClipHostProxyErrorHandler
        },
        // Same-origin in dev so custom headers (e.g. X-IntelliTools-Clip-Session) avoid browser CORS preflight issues.
        "/api": {
          target: devBackendTarget,
          changeOrigin: true,
          configure: attachClipHostProxyErrorHandler
        }
      }
    },
    optimizeDeps: {
      include: ["@mdx-js/react", "react-quill", "quill"],
      esbuildOptions: {
        target: "esnext"
      }
    },
    esbuild: {
      target: "esnext"
    },
    build: {
      outDir: "dist",
      emptyOutDir: true,
      // CodeMirror / MDX bundles assume modern syntax; legacy targets break esbuild transpile.
      target: "esnext"
    }
  };
});
