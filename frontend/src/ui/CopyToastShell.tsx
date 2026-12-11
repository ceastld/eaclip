import { useEffect } from "react";
import { onBridgeEvent } from "../bridge/hostClient";
import { applyStoredClipAppearance, clipApi, type ClipConfigDto } from "../core/apiClient";
import { readThemeDomRevision } from "../core/uiThemeMode";
import { AppErrorBoundary } from "./AppErrorBoundary";
import { CopyToastOverlayPage } from "./CopyToastOverlayPage";
import { ToastProvider } from "./ToastHost";

/** Dedicated Rust toast HWND: no history, favorites, title bar or route tree. */
export function CopyToastShell(): JSX.Element {
  useEffect(() => {
    let disposed = false;
    let pushRevision = 0;
    let retryTimer: ReturnType<typeof setTimeout> | undefined;
    let attempts = 0;
    const unsubscribe = onBridgeEvent("clipConfigChanged", (data) => {
      if (!data || typeof data !== "object" || typeof (data as ClipConfigDto).uiThemeMode !== "string") return;
      pushRevision += 1;
      applyStoredClipAppearance(data as ClipConfigDto);
    });
    const syncAppearance = async (): Promise<void> => {
      const revision = readThemeDomRevision();
      const requestPushRevision = pushRevision;
      try {
        const config = await clipApi.getConfig({ syncAppearance: false });
        if (!disposed && requestPushRevision === pushRevision && revision === readThemeDomRevision()) {
          applyStoredClipAppearance(config);
        }
      } catch {
        if (!disposed && attempts++ < 12) {
          retryTimer = setTimeout(() => { void syncAppearance(); }, 400);
        }
      }
    };
    void syncAppearance();
    return () => {
      disposed = true;
      unsubscribe();
      if (retryTimer !== undefined) clearTimeout(retryTimer);
    };
  }, []);

  return (
    <AppErrorBoundary>
      <ToastProvider>
        <CopyToastOverlayPage />
      </ToastProvider>
    </AppErrorBoundary>
  );
}
