import { lazy, Suspense, useCallback, useEffect, useRef, useState, type ComponentType } from "react";
import { Navigate, NavLink, Outlet, Route, Routes, useLocation, useNavigate } from "react-router-dom";
import { postClipboardHostChrome } from "../core/clipboardHostChrome";
import { isEditableTextKeyboardTarget } from "../core/editableDom";
import { applyStoredClipAppearance, clipApi, type ClipConfigDto } from "../core/apiClient";
import { onBridgeEvent } from "../bridge/hostClient";
import { discoverClipHostApiPorts } from "../core/clipHostPortDiscovery";
import { getInitialSpaRoute, isClipHostTitleBarVisible, isDevPreviewShellEnabled } from "../core/clipHostEnvironment";
import { useClipHostWebView } from "../core/useClipHostWebView";
import { PANEL_HOST_SETTINGS_EVENT } from "../core/panelHostChrome";
import { isPanelHostSettingsRoute, PANEL_CLOUD_SYNC_ROUTE, PANEL_SETTINGS_ROUTE, buildPanelHostRoute } from "../core/panelHostTitleBar";
import { isAppHostTitleBarRoute } from "../core/appHostTitleBar";
import { isMainHostTitleBarRoute, MAIN_HOST_HOME_ROUTE } from "../core/mainHostTitleBar";
import { CLOUD_SYNC_UI_VISIBLE } from "../core/cloudSyncFeature";
import { getLocalApiPortForProduction, setDevApiPortOverride } from "../core/localBackendEndpoint";
import { MainHostShell } from "./MainHostShell";
import { ClipHostTitleBar } from "./ClipHostTitleBar";
import { ToastProvider } from "./ToastHost";
import {
  CeaWindowBackgroundImageChangeEvent,
  syncWindowBackgroundImageFromPath
} from "../core/clipWindowBackgroundImage";
import { CeaClipThemeChangeEvent } from "../core/clipThemePalette";
import { applyUiThemeModeToDocument, readBootstrappedThemeMode, readThemeDomRevision, type UiThemeMode } from "../core/uiThemeMode";
import { DevPreviewSimulatedWindow } from "./DevPreviewSimulatedWindow";
import { ClipListItemFaIcon, type FaIconGlyph } from "./clipListItemFaIcons";
import {
  faLightBars,
  faLightClipboard,
  faLightCommentAltCheck,
  faLightDesktop,
  faLightHistory,
  faLightMoon,
  faLightPaste,
  faLightSun,
  faLightThLarge,
  faLightWindowMaximize,
  faLightEyeSlash,
  faLightGlobe,
  faLightPlug,
  faLightSlidersH
} from "./devPreviewSidebarIcons";
import { faLightCloud, faLightCog, faLightEdit, faLightListOl, faLightStar } from "./clipListItemFaIcons";
import { faLightHome, faLightQuestionCircle, faLightUser } from "./mainHostSidebarIcons";
import { ClipboardFavoritesKeepAlive } from "./ClipboardFavoritesKeepAlive";
import { AppErrorBoundary } from "./AppErrorBoundary";

/** Vite/WebView dynamic import can fail once (transform race); React.lazy would then stay pending forever. */
function lazyWithRetry<T extends { default: ComponentType<any> }>(importer: () => Promise<T>) {
  return lazy(async () => {
    try {
      return await importer();
    } catch {
      await new Promise((resolve) => window.setTimeout(resolve, 250));
      return await importer();
    }
  });
}

const ClipQuickEditPage = lazyWithRetry(() =>
  import("./ClipQuickEditPage").then((module) => ({ default: module.ClipQuickEditPage }))
);
const CopyToastOverlayPage = lazyWithRetry(() =>
  import("./CopyToastOverlayPage").then((module) => ({ default: module.CopyToastOverlayPage }))
);
const QuickPasteOverlayPage = lazyWithRetry(() =>
  import("./QuickPasteOverlayPage").then((module) => ({ default: module.QuickPasteOverlayPage }))
);
const SuperMenuOverlayPage = lazyWithRetry(() =>
  import("./SuperMenuOverlayPage").then((module) => ({ default: module.SuperMenuOverlayPage }))
);
const ContextMenuPopupPage = lazyWithRetry(() =>
  import("./ContextMenuPopupPage").then((module) => ({ default: module.ContextMenuPopupPage }))
);
const CloudSyncPage = lazyWithRetry(() =>
  import("./CloudSyncPage").then((module) => ({ default: module.CloudSyncPage }))
);
const PanelHostSettingsPage = lazyWithRetry(() =>
  import("./PanelHostSettingsPage").then((module) => ({ default: module.PanelHostSettingsPage }))
);
const PanelPage = lazyWithRetry(() =>
  import("./PanelPage").then((module) => ({ default: module.PanelPage }))
);
const FavoriteEditorsDevPage = lazyWithRetry(() =>
  import("./FavoriteEditorsDevPage").then((module) => ({ default: module.FavoriteEditorsDevPage }))
);
const HidePolicyDevPage = lazyWithRetry(() =>
  import("./HidePolicyDevPage").then((module) => ({ default: module.HidePolicyDevPage }))
);

type DebugNavItem = {
  readonly to: string;
  readonly label: string;
  readonly glyph: FaIconGlyph;
};

const ROUTE_LOAD_SLOW_MS = 8000;

function LazyRouteOutlet(): JSX.Element {
  return (
    <Suspense fallback={<AppRouteLoading />}>
      <Outlet />
    </Suspense>
  );
}

function AppRouteLoading(): JSX.Element {
  const [slow, setSlow] = useState(false);
  useEffect(() => {
    const timer = window.setTimeout(() => setSlow(true), ROUTE_LOAD_SLOW_MS);
    return () => window.clearTimeout(timer);
  }, []);
  return (
    <div className="app-route-loading" role="status" aria-live="polite">
      {slow ? (
        <div className="app-route-loading-slow">
          <div>打开时间过长</div>
          <button
            type="button"
            className="app-route-loading-retry"
            onClick={() => window.location.reload()}
          >
            重新加载
          </button>
        </div>
      ) : (
        "正在打开…"
      )}
    </div>
  );
}

const CLIPBOARD_DEBUG_NAV_ITEMS: readonly DebugNavItem[] = [
  { to: "/clipboard", label: "剪贴板", glyph: faLightClipboard },
  { to: "/favorites", label: "收藏", glyph: faLightStar },
  { to: "/settings", label: "设置", glyph: faLightCog },
  { to: "/docs", label: "帮助", glyph: faLightQuestionCircle },
  { to: "/dev/favorite-editors", label: "收藏编辑器 Dev", glyph: faLightEdit },
  { to: "/dev/gpui-alignment", label: "GPUI 设计对齐", glyph: faLightThLarge },
  { to: "/dev/hide-policy", label: "隐藏策略", glyph: faLightEyeSlash }
];

const MAIN_HOST_DEBUG_NAV_ITEMS: readonly DebugNavItem[] = [
  { to: MAIN_HOST_HOME_ROUTE, label: "首页", glyph: faLightHome },
  { to: "/main/settings", label: "设置", glyph: faLightCog },
  { to: "/main/settings/menu_global", label: "菜单", glyph: faLightListOl },
  { to: "/main/docs", label: "帮助", glyph: faLightQuestionCircle },
  { to: "/main/sync", label: "云同步", glyph: faLightCloud }
];

const APP_HOST_DEBUG_NAV_ITEMS: readonly DebugNavItem[] = [
  { to: "/settings", label: "设置", glyph: faLightCog },
  { to: "/settings/global", label: "全局", glyph: faLightGlobe },
  { to: "/settings/clip", label: "剪贴板", glyph: faLightClipboard },
  { to: "/settings/panel", label: "面板", glyph: faLightThLarge },
  { to: "/settings/user", label: "用户", glyph: faLightUser },
  { to: "/docs", label: "帮助", glyph: faLightQuestionCircle },
  { to: "/sync", label: "云同步", glyph: faLightCloud }
];

const PANEL_DEBUG_NAV_ITEMS: readonly DebugNavItem[] = [
  { to: "/panel", label: "超级面板", glyph: faLightThLarge },
  { to: PANEL_CLOUD_SYNC_ROUTE, label: "云同步", glyph: faLightCloud },
  { to: "/panel/settings", label: "面板设置", glyph: faLightSlidersH },
];

type DevPreviewWindowMode =
  | "clipboard"
  | "panel"
  | "app"
  | "main"
  | "quick-paste"
  | "copy-toast"
  | "super-menu";

const DEV_PREVIEW_WINDOW_MODES: ReadonlyArray<{
  mode: DevPreviewWindowMode;
  label: string;
  glyph: FaIconGlyph;
}> = [
  { mode: "clipboard", label: "剪贴板窗口", glyph: faLightClipboard },
  { mode: "panel", label: "超级面板", glyph: faLightThLarge },
  { mode: "main", label: "主窗口", glyph: faLightWindowMaximize },
  { mode: "app", label: "旧路由", glyph: faLightHistory },
  { mode: "quick-paste", label: "快捷粘贴", glyph: faLightPaste },
  { mode: "copy-toast", label: "剪贴板改变提示", glyph: faLightCommentAltCheck },
  { mode: "super-menu", label: "超级菜单", glyph: faLightBars }
];

/** A custom theme highlights none of these until the user picks one. */
const DEV_THEME_OPTIONS: ReadonlyArray<{ mode: UiThemeMode; label: string; glyph: FaIconGlyph }> = [
  { mode: "auto", label: "跟随系统", glyph: faLightDesktop },
  { mode: "light", label: "浅色", glyph: faLightSun },
  { mode: "dark", label: "暗色", glyph: faLightMoon }
];

export function AppShell(): JSX.Element {
  const location = useLocation();
  // A fresh document retires the previous product bridge/SSE/heartbeat before
  // main.tsx mounts the standalone fixture page. Normal routes keep their shell.
  if (location.pathname === "/dev/gpui-alignment") {
    return <StandaloneGpuiPreviewRedirect />;
  }
  return <ProductAppShell />;
}

function StandaloneGpuiPreviewRedirect(): JSX.Element {
  const reloadStarted = useRef(false);
  useEffect(() => {
    if (reloadStarted.current) return;
    reloadStarted.current = true;
    window.location.replace(window.location.href);
  }, []);
  return <div role="status">正在打开独立设计样例…</div>;
}

function ProductAppShell(): JSX.Element {
  const location = useLocation();
  const navigate = useNavigate();
  const isPanelRoute =
    location.pathname === "/panel" || location.pathname.startsWith("/panel/");
  const isMainHostRoute = isMainHostTitleBarRoute(location.pathname);
  const isAppHostRoute = isAppHostTitleBarRoute(location.pathname);
  const [themeMode, setThemeMode] = useState<UiThemeMode>(readBootstrappedThemeMode);
  const [devPortInput, setDevPortInput] = useState<string>(() =>
    import.meta.env.DEV ? String(getLocalApiPortForProduction()) : ""
  );
  const [devPortError, setDevPortError] = useState<string>("");
  const [discoveredPorts, setDiscoveredPorts] = useState<number[]>([]);
  const [portScanBusy, setPortScanBusy] = useState(false);
  const [portPickerOpen, setPortPickerOpen] = useState(false);
  const [devPortFlyoutOpen, setDevPortFlyoutOpen] = useState(false);
  const devPortFlyoutRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!devPortFlyoutOpen) {
      return;
    }
    const onPointerDown = (event: PointerEvent): void => {
      if (!devPortFlyoutRef.current?.contains(event.target as Node)) {
        setDevPortFlyoutOpen(false);
      }
    };
    const onKeyDown = (event: KeyboardEvent): void => {
      if (event.key === "Escape") {
        setDevPortFlyoutOpen(false);
      }
    };
    document.addEventListener("pointerdown", onPointerDown, true);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [devPortFlyoutOpen]);
  const portScanAbortRef = useRef<AbortController | null>(null);

  useEffect(() => {
    const go = (route: unknown): void => {
      if (typeof route !== "string" || !route.startsWith("/") || route.startsWith("//")) {
        return;
      }
      navigate(route);
    };
    const hostWindow = window as Window & {
      __clipHostNavigate?: (route: string) => void;
      __clipHostDrainRoute?: () => void;
    };
    const navigateFromHost = (route: string): void => go(route);
    hostWindow.__clipHostNavigate = navigateFromHost;
    hostWindow.__clipHostDrainRoute?.();
    const onNav = (event: Event): void => {
      go((event as CustomEvent<string>).detail);
    };
    window.addEventListener("cliphost-navigate", onNav);
    return () => {
      if (hostWindow.__clipHostNavigate === navigateFromHost) {
        delete hostWindow.__clipHostNavigate;
      }
      window.removeEventListener("cliphost-navigate", onNav);
    };
  }, [navigate]);

  useEffect(() => {
    let disposed = false;
    let configPushRevision = 0;
    let retryTimer: ReturnType<typeof setInterval> | undefined;

    const applyConfigAppearance = (config: ClipConfigDto): void => {
      setThemeMode(applyStoredClipAppearance(config));
    };
    const unsubscribe = onBridgeEvent("clipConfigChanged", (data) => {
      if (!data || typeof data !== "object" || typeof (data as ClipConfigDto).uiThemeMode !== "string") return;
      configPushRevision += 1;
      applyConfigAppearance(data as ClipConfigDto);
    });
    const syncThemeFromHost = async (): Promise<boolean> => {
      const revision = readThemeDomRevision();
      const pushRevision = configPushRevision;
      try {
        const config = await clipApi.getConfig({ syncAppearance: false });
        // A pushed config or a local theme click wins over an older startup read.
        if (!disposed && pushRevision === configPushRevision && revision === readThemeDomRevision()) {
          applyConfigAppearance(config);
        }
        return true;
      } catch {
        return false;
      }
    };

    void (async () => {
      if (await syncThemeFromHost() || disposed) {
        return;
      }

      let attempts = 0;
      retryTimer = setInterval(() => {
        attempts += 1;
        void syncThemeFromHost().then((ok) => {
          if (ok && retryTimer !== undefined) {
            clearInterval(retryTimer);
            retryTimer = undefined;
          } else if (attempts >= 12 && retryTimer !== undefined) {
            clearInterval(retryTimer);
            retryTimer = undefined;
          }
        });
      }, 400);
    })();

    return () => {
      disposed = true;
      unsubscribe();
      if (retryTimer !== undefined) {
        clearInterval(retryTimer);
      }
    };
  }, []);

  useEffect(() => {
    const path = location.pathname || "/";
    if (path === "/clipboard" || path.startsWith("/clipboard/")) {
      // ClipboardPage owns host chrome for /clipboard (includes inline / drawer editing).
      return;
    }
    if (isPanelHostSettingsRoute(path)) {
      // Super-panel host title bar owns chrome on /panel/settings.
      return;
    }
    if (isMainHostTitleBarRoute(path)) {
      return;
    }
    if (isAppHostTitleBarRoute(path)) {
      // App hub title bar is owned by SettingsLayout / Docs / CloudSync pages.
      return;
    }
    postClipboardHostChrome(`${path}${location.search || ""}`, false);
  }, [location.pathname, location.search]);

  useEffect(() => {
    const onPanelSettings = (): void => {
      navigate(buildPanelHostRoute(PANEL_SETTINGS_ROUTE, location.search || ""));
    };
    window.addEventListener(PANEL_HOST_SETTINGS_EVENT, onPanelSettings);
    return () => window.removeEventListener(PANEL_HOST_SETTINGS_EVENT, onPanelSettings);
  }, [navigate, location.search]);

  /** Exit ClipHost no-focus mode when user focuses a text input (settings, favorites, etc.). */
  useEffect(() => {
    const route = `${location.pathname}${location.search || ""}`;
    const onFocusInCapture = (ev: Event): void => {
      if (isEditableTextKeyboardTarget(ev.target)) {
        postClipboardHostChrome(route, false, true);
      }
    };
    document.addEventListener("focusin", onFocusInCapture, true);
    return () => {
      document.removeEventListener("focusin", onFocusInCapture, true);
    };
  }, [location.pathname, location.search]);

  useEffect(() => {
    const onThemeChanged = (event: Event) => {
      const mode = applyUiThemeModeToDocument((event as CustomEvent<string>).detail);
      setThemeMode(mode);
    };

    const onClipThemeChanged = (event: Event) => {
      const detail = (event as CustomEvent<{
        uiThemeMode?: string | null;
        windowBackground?: string | null;
        fontForeground?: string | null;
        systemTheme?: string | null;
        windowBackgroundBlend?: number | null;
        windowBackgroundFrostedGlass?: boolean | null;
      }>).detail;
      const mode = applyUiThemeModeToDocument(detail?.uiThemeMode, detail);
      setThemeMode(mode);
    };

    window.addEventListener("cea-theme-mode-change", onThemeChanged as EventListener);
    window.addEventListener(CeaClipThemeChangeEvent, onClipThemeChanged as EventListener);
    return () => {
      window.removeEventListener("cea-theme-mode-change", onThemeChanged as EventListener);
      window.removeEventListener(CeaClipThemeChangeEvent, onClipThemeChanged as EventListener);
    };
  }, []);

  useEffect(() => {
    const onBackgroundImageChanged = (event: Event) => {
      const path = (event as CustomEvent<string>).detail;
      syncWindowBackgroundImageFromPath(path);
    };

    window.addEventListener(CeaWindowBackgroundImageChangeEvent, onBackgroundImageChanged as EventListener);
    return () => {
      window.removeEventListener(CeaWindowBackgroundImageChangeEvent, onBackgroundImageChanged as EventListener);
    };
  }, []);

  useEffect(() => {
    return () => {
      portScanAbortRef.current?.abort();
    };
  }, []);

  const applyDevPort = useCallback((port: number) => {
    setDevPortError("");
    setDevPortInput(String(port));
    setDevApiPortOverride(port);
  }, []);

  const applyThemeMode = useCallback(async (mode: UiThemeMode) => {
    const systemTheme = document.documentElement.getAttribute("data-system-theme");
    // Paint once. The following config read must not write the previous theme back.
    applyUiThemeModeToDocument(mode, { systemTheme });
    setThemeMode(mode);
    try {
      const c = await clipApi.getConfig({ syncAppearance: false });
      if (c.uiThemeMode !== mode) {
        await clipApi.updateConfig({ ...c, uiThemeMode: mode });
      }
    } catch {
      // Keep local data-theme when host is unreachable.
    }
  }, []);

  const runDevPortDiscovery = useCallback(async () => {
    portScanAbortRef.current?.abort();
    const ac = new AbortController();
    portScanAbortRef.current = ac;
    setPortScanBusy(true);
    try {
      const ports = await discoverClipHostApiPorts(ac.signal);
      if (ac.signal.aborted) {
        return;
      }
      setDiscoveredPorts(ports);
      if (ports.length === 1) {
        applyDevPort(ports[0]);
        setPortPickerOpen(false);
      } else {
        setPortPickerOpen(true);
      }
    } finally {
      // Only clear busy for the scan that still owns the ref (avoids races when a new click aborts the previous run).
      if (portScanAbortRef.current === ac) {
        setPortScanBusy(false);
      }
    }
  }, [applyDevPort]);

  const tryApplyPortFromInput = useCallback(() => {
    const value = Number.parseInt(devPortInput.trim(), 10);
    if (!Number.isFinite(value) || value < 1 || value > 65535) {
      setDevPortError("端口范围必须是 1-65535");
      return;
    }
    applyDevPort(value);
  }, [devPortInput, applyDevPort]);

  const onProbeClick = useCallback(() => {
    void runDevPortDiscovery();
  }, [runDevPortDiscovery]);

  const onPickDiscoveredPort = useCallback(
    (port: number) => {
      applyDevPort(port);
      setPortPickerOpen(false);
    },
    [applyDevPort]
  );

  const isCopyToastOverlay =
    location.pathname === "/overlay/copy-toast" ||
    location.pathname.startsWith("/overlay/copy-toast/");
  const isQuickPasteOverlay =
    location.pathname === "/overlay/quick-paste" ||
    location.pathname.startsWith("/overlay/quick-paste/");
  const isSuperMenuOverlay =
    location.pathname === "/overlay/super-menu" ||
    location.pathname.startsWith("/overlay/super-menu/");

  const devPreviewWindowMode: DevPreviewWindowMode = isCopyToastOverlay
    ? "copy-toast"
    : isQuickPasteOverlay
    ? "quick-paste"
    : isSuperMenuOverlay
      ? "super-menu"
      : isMainHostRoute
        ? "main"
        : isPanelRoute
          ? "panel"
          : isAppHostRoute
            ? "app"
            : "clipboard";
  const devPreviewNavItems = (
    devPreviewWindowMode === "quick-paste" ||
    devPreviewWindowMode === "copy-toast" ||
    devPreviewWindowMode === "super-menu"
      ? []
      : devPreviewWindowMode === "main"
        ? MAIN_HOST_DEBUG_NAV_ITEMS
        : devPreviewWindowMode === "panel"
          ? PANEL_DEBUG_NAV_ITEMS
          : devPreviewWindowMode === "app"
            ? APP_HOST_DEBUG_NAV_ITEMS
            : CLIPBOARD_DEBUG_NAV_ITEMS
  ).filter((item) => CLOUD_SYNC_UI_VISIBLE || !item.to.includes("/sync"));

  const selectDevPreviewWindowMode = useCallback(
    (mode: DevPreviewWindowMode) => {
      setDevPortError("");
      navigate(
        mode === "copy-toast"
          ? "/overlay/copy-toast"
          : mode === "quick-paste"
          ? "/overlay/quick-paste"
          : mode === "super-menu"
            ? "/overlay/super-menu"
            : mode === "main"
              ? MAIN_HOST_HOME_ROUTE
              : mode === "panel"
                ? "/panel"
                : mode === "app"
                  ? "/settings"
                  : "/clipboard"
      );
    },
    [navigate]
  );

  const inClipHostWebView = useClipHostWebView();
  const isContextMenuOverlay = location.pathname === "/overlay/context-menu";
  const isTransparentOverlay = isCopyToastOverlay || isQuickPasteOverlay || isSuperMenuOverlay || isContextMenuOverlay;
  const isHidePolicyDevPage =
    location.pathname === "/dev/hide-policy" || location.pathname.startsWith("/dev/hide-policy/");
  const showDevPreview = isDevPreviewShellEnabled(inClipHostWebView);
  const showTitleBar = isClipHostTitleBarVisible() && !isTransparentOverlay && !isHidePolicyDevPage;

  const devPreviewRoutes = (
    <Routes>
      <Route path="/index.html" element={<Navigate to={getInitialSpaRoute() ?? "/clipboard"} replace />} />
      <Route path="/" element={<Navigate to={getInitialSpaRoute() ?? "/clipboard"} replace />} />
      {/* Eager clipboard/favorites: must not sit behind Suspense 「正在打开…」. */}
      <Route element={<ClipboardFavoritesKeepAlive />}>
        <Route path="/clipboard" element={null} />
        <Route path="/favorites" element={null} />
        <Route path="/favorites/new" element={null} />
      </Route>
      <Route element={<LazyRouteOutlet />}>
        <Route path="/overlay/copy-toast" element={<CopyToastOverlayPage />} />
        <Route path="/overlay/quick-paste" element={<QuickPasteOverlayPage />} />
        <Route path="/overlay/super-menu" element={<SuperMenuOverlayPage />} />
        <Route path="/overlay/context-menu" element={<ContextMenuPopupPage />} />
        <Route path="/quick-edit" element={<ClipQuickEditPage />} />
        <Route path="/editor" element={<Navigate to="/clipboard" replace />} />
        <Route path="/dev/favorite-editors" element={<FavoriteEditorsDevPage />} />
        <Route path="/dev/hide-policy" element={<HidePolicyDevPage />} />
        <Route path="/settings/*" element={<Navigate to="/main/settings" replace />} />
        <Route path="/docs" element={<Navigate to="/main/docs" replace />} />
        <Route path="/main/*" element={<MainHostShell />} />
        <Route path="/panel/settings/*" element={<PanelHostSettingsPage />} />
        {CLOUD_SYNC_UI_VISIBLE ? (
          <Route path="/panel/sync" element={<CloudSyncPage embedInPanelHost />} />
        ) : (
          <Route path="/panel/sync/*" element={<Navigate to="/panel" replace />} />
        )}
        <Route path="/panel" element={<PanelPage />} />
        {CLOUD_SYNC_UI_VISIBLE ? (
          <Route path="/sync" element={<Navigate to="/main/sync" replace />} />
        ) : (
          <Route path="/sync/*" element={<Navigate to={MAIN_HOST_HOME_ROUTE} replace />} />
        )}
      </Route>
    </Routes>
  );

  const devPreviewSimulatedClipboardWindow = devPreviewWindowMode === "clipboard" && !isHidePolicyDevPage;

  const devPreviewFrame = (
    <div
      className={[
        "app-dev-preview-frame",
        devPreviewSimulatedClipboardWindow
          ? "app-dev-preview-frame--simulated-window app-dev-preview-checkerboard"
          : ""
      ]
        .filter(Boolean)
        .join(" ")}
    >
      {devPreviewSimulatedClipboardWindow ? (
        <DevPreviewSimulatedWindow aria-label="剪贴板窗口预览">
          {showTitleBar ? <ClipHostTitleBar /> : null}
            <main className="app-shell-content">
            {devPreviewRoutes}
          </main>
        </DevPreviewSimulatedWindow>
      ) : (
        <>
          {showTitleBar ? <ClipHostTitleBar /> : null}
            <main className="app-shell-content">
            {devPreviewRoutes}
          </main>
        </>
      )}
    </div>
  );

  return (
    <AppErrorBoundary>
    <ToastProvider>
    <div
      className={[
        "app-shell",
        inClipHostWebView ? "app-shell--host-webview" : "",
        isCopyToastOverlay ? "app-shell--toast-overlay" : "",
        isQuickPasteOverlay ? "app-shell--quick-paste-overlay" : "",
        isSuperMenuOverlay ? "app-shell--super-menu-overlay" : "",
        isMainHostRoute ? "app-shell--main-host" : "",
        showDevPreview && devPreviewSimulatedClipboardWindow
          ? "app-shell--dev-preview-clipboard-window"
          : "",
        showDevPreview ? "app-shell--dev-preview" : ""
      ]
        .filter(Boolean)
        .join(" ")}
    >
      {showDevPreview ? (
        <>
          <aside className="app-dev-sidebar" aria-label="开发预览">
            <div className="app-dev-rail-group" role="group" aria-label="预览窗口类型">
              {DEV_PREVIEW_WINDOW_MODES.map(({ mode, label, glyph }) => (
                <button
                  key={mode}
                  type="button"
                  className={devPreviewWindowMode === mode ? "app-dev-rail-btn is-active" : "app-dev-rail-btn"}
                  title={label}
                  aria-label={label}
                  aria-pressed={devPreviewWindowMode === mode}
                  onClick={() => selectDevPreviewWindowMode(mode)}
                >
                  <ClipListItemFaIcon glyph={glyph} size={15} />
                </button>
              ))}
            </div>

            {devPreviewNavItems.length > 0 ? (
              <>
                <div className="app-dev-rail-divider" aria-hidden />
                <nav className="app-dev-rail-group" aria-label="Debug 页面导航">
                  {devPreviewNavItems.map((item) => (
                    <NavLink
                      key={item.to}
                      to={item.to}
                      end={item.to === "/panel" || item.to === "/clipboard" || item.to === MAIN_HOST_HOME_ROUTE}
                      title={item.label}
                      aria-label={item.label}
                      className={({ isActive }) => (isActive ? "app-dev-rail-btn is-active" : "app-dev-rail-btn")}
                    >
                      <ClipListItemFaIcon glyph={item.glyph} size={15} />
                    </NavLink>
                  ))}
                </nav>
              </>
            ) : null}

            <div className="app-dev-rail-bottom">
              <div className="app-dev-rail-segmented" role="group" aria-label="界面主题">
                {DEV_THEME_OPTIONS.map(({ mode, label, glyph }) => (
                  <button
                    key={mode}
                    type="button"
                    className={themeMode === mode ? "app-dev-rail-segment is-active" : "app-dev-rail-segment"}
                    title={`界面主题：${label}`}
                    aria-label={`界面主题：${label}`}
                    aria-pressed={themeMode === mode}
                    onClick={() => void applyThemeMode(mode)}
                  >
                    <ClipListItemFaIcon glyph={glyph} size={14} />
                  </button>
                ))}
              </div>
              <div className="app-dev-rail-port" ref={devPortFlyoutRef}>
                <button
                  type="button"
                  className={[
                    "app-dev-rail-btn",
                    devPortFlyoutOpen ? "is-active" : "",
                    devPortError ? "has-error" : ""
                  ]
                    .filter(Boolean)
                    .join(" ")}
                  title={`后端端口：${devPortInput || "未设置"}`}
                  aria-label="后端端口"
                  aria-expanded={devPortFlyoutOpen}
                  onClick={() => setDevPortFlyoutOpen((open) => !open)}
                >
                  <ClipListItemFaIcon glyph={faLightPlug} size={15} />
                </button>
                {devPortFlyoutOpen ? (
                  <div className="app-dev-port-flyout" role="dialog" aria-label="后端端口">
                    <div className="app-dev-debug-group-label">后端端口</div>
                    {devPortError ? <span className="app-dev-error">{devPortError}</span> : null}
                    <div className="app-dev-port-actions">
                      <input
                        className="app-dev-port-input"
                        type="number"
                        min={1}
                        max={65535}
                        placeholder="端口"
                        aria-label="后端端口（手动输入后按 Enter 应用）"
                        value={devPortInput}
                        autoFocus
                        onChange={(e) => setDevPortInput(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") {
                            e.preventDefault();
                            tryApplyPortFromInput();
                          }
                        }}
                      />
                      <button type="button" disabled={portScanBusy} onClick={onProbeClick}>
                        探测
                      </button>
                    </div>
                    {portPickerOpen ? (
                      <div className="app-dev-port-picker" aria-label="探测到的 ClipHost 端口">
                        {discoveredPorts.length === 0 ? (
                          <div className="app-dev-port-picker-status">未发现可用端口</div>
                        ) : (
                          <ul className="app-dev-port-picker-list" role="listbox">
                            {discoveredPorts.map((p) => (
                              <li key={p} role="none">
                                <button
                                  type="button"
                                  className="app-dev-port-picker-item"
                                  role="option"
                                  onClick={() => onPickDiscoveredPort(p)}
                                >
                                  {p}
                                </button>
                              </li>
                            ))}
                          </ul>
                        )}
                      </div>
                    ) : null}
                  </div>
                ) : null}
              </div>
            </div>
          </aside>
          {devPreviewFrame}
        </>
      ) : (
        <>
          {showTitleBar ? <ClipHostTitleBar /> : null}
            <main className="app-shell-content">
            {devPreviewRoutes}
          </main>
        </>
      )}
    </div>
    </ToastProvider>
    </AppErrorBoundary>
  );
}
