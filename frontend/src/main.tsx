import React from "react";
import { createRoot } from "react-dom/client";
import { BrowserRouter } from "react-router-dom";
import { initHostBridge, pingHost } from "./bridge/hostClient";
import type { HostPingResult } from "./bridge/types";
import { resolveAuthoritativeClipHostApiPort } from "./core/clipHostPortDiscovery";
import { isClipHostWebView, isTauriClipHost, readHostBootWindowLabel } from "./core/clipHostEnvironment";
import { getLocalApiPortForProduction, syncLocalApiPortFromHost } from "./core/localBackendEndpoint";
import { installEarlyUiThemeSync } from "./core/uiThemeMode";
import "./ui/app.css";
import "./ui/SettingsControls.css";
import "./ui/SettingsLayout.css";

/**
 * Bridge RPC has no timeout of its own. A WebView whose host does not answer `ping`
 * must still mount the SPA, otherwise a transparent overlay shows only the dark shell.
 */
const HOST_PING_BEFORE_MOUNT_TIMEOUT_MS = 1200;

function pingHostBeforeMount(): Promise<HostPingResult | null> {
  return new Promise((resolve) => {
    const timer = window.setTimeout(() => resolve(null), HOST_PING_BEFORE_MOUNT_TIMEOUT_MS);
    pingHost()
      .then((result) => {
        window.clearTimeout(timer);
        resolve(result);
      })
      .catch(() => {
        window.clearTimeout(timer);
        resolve(null);
      });
  });
}

async function syncLocalApiPortFromHostBeforeMount(): Promise<void> {
  const ping = await pingHostBeforeMount();
  if (ping && typeof ping.apiPort === "number" && Number.isFinite(ping.apiPort)) {
    syncLocalApiPortFromHost(ping.apiPort);
  }

  const verified = await resolveAuthoritativeClipHostApiPort({
    preferredPort: getLocalApiPortForProduction()
  });
  if (verified !== null) {
    syncLocalApiPortFromHost(verified);
  }
}

async function bootstrap(): Promise<void> {
  const rootEl = document.getElementById("root");
  if (!rootEl) {
    return;
  }

  // A direct design preview is standalone: no host discovery, theme sync,
  // clipboard transport, or API initialization is needed for static fixtures.
  if (window.location.pathname === "/dev/gpui-alignment") {
    const { GpuiAlignmentPage } = await import("./ui/GpuiAlignmentPage");
    createRoot(rootEl).render(
      <React.StrictMode><BrowserRouter><GpuiAlignmentPage /></BrowserRouter></React.StrictMode>
    );
    return;
  }

  installEarlyUiThemeSync();
  // Persist sticky Tauri host-kind before the first RPC so WebViewTransport is never used.
  isTauriClipHost();

  try {
    // Copy notifications never navigate within their own HWND. Keep history,
    // favorites and editor route modules out of this short-lived surface.
    const Shell = isTauriClipHost() && readHostBootWindowLabel() === "context-menu"
      ? (await import("./ui/ContextMenuPopupPage")).ContextMenuPopupPage
      : isTauriClipHost() && readHostBootWindowLabel() === "copy-toast"
      ? (await import("./ui/CopyToastShell")).CopyToastShell
      : (await import("./ui/AppShell")).AppShell;
    createRoot(rootEl).render(
      <React.StrictMode>
        <BrowserRouter>
          <Shell />
        </BrowserRouter>
      </React.StrictMode>
    );
    try {
      sessionStorage.removeItem("cliphost-boot-reload");
    } catch {
      // ignore
    }
  } catch (error) {
    const fallback = document.getElementById("boot-fallback");
    if (fallback) {
      fallback.textContent = `界面出错：${error instanceof Error ? error.message : String(error)}`;
    }
    console.error("ClipHost SPA failed to mount", error);
    return;
  }

  initHostBridge();

  // List data uses WebView bridge RPC; image previews use loopback HTTP and need the live listen port.
  if (!import.meta.env.DEV && isClipHostWebView()) {
    void syncLocalApiPortFromHostBeforeMount();
  }
}

void bootstrap();
