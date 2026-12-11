import { useCallback, useEffect, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { NavLink, useLocation, useNavigate } from "react-router-dom";
import { postClipboardHostChrome } from "../core/clipboardHostChrome";
import { CLIPBOARD_HOST_NAV_ITEMS, type ClipHostTitleBarNavItem } from "../core/clipboardHostTitleBar";
import { useClipHostTitleBarNavFit } from "../core/useClipHostTitleBarNavFit";
import {
  isClipHostTitleBarDevPreview,
  isClipHostTitleBarMockEnabled,
  isClipHostTitleBarVisible,
  isClipHostWebView,
  isTauriClipHost,
  readHostBootWindowLabel
} from "../core/clipHostEnvironment";
import { postPanelHostCommand } from "../core/panelHostChrome";
import {
  isPanelHostSubChromeRoute,
  isPanelHostTitleBarRoute,
  buildPanelHostRoute,
  PANEL_CLOUD_SYNC_ROUTE,
  PANEL_SETTINGS_ROUTE
} from "../core/panelHostTitleBar";
import {
  APP_HOST_NAV_ITEMS,
  APP_HOST_SETTINGS_ROUTE,
  isAppHostTitleBarRoute
} from "../core/appHostTitleBar";
import { isMainHostTitleBarRoute, MAIN_HOST_DOCS_ROUTE, MAIN_HOST_HOME_ROUTE, MAIN_HOST_SETTINGS_ROUTE, MAIN_HOST_TITLEBAR_NAV, isMainHostSettingsRoute, resolveMainHostTitleBarContextLabel } from "../core/mainHostTitleBar";
import {
  getMainHostSearchQuery,
  setMainHostSearchQuery,
  subscribeMainHostSearchQuery
} from "../core/mainHostSearchChrome";
import { FilterBox } from "./FilterBox";
import {
  computeClipHostTitleBarChrome,
  subscribeClipHostTitleBarResolved,
  syncClipHostTitleBarRoute
} from "../core/clipHostTitleBarChrome";
import {
  CLIP_HOST_TITLE_BAR_HEIGHT_PX,
  CLIP_HOST_WINDOW_TOP_SAFE_PX,
  type ClipHostTitleBarButtonSpec,
  type ClipHostTitleBarChromeSpec,
  type ClipHostWindowStateDetail
} from "../core/clipHostTitleBarTypes";
import {
  beginClipHostWindowDragMove,
  CLIP_HOST_NATIVE_DRAG_REGIONS_CLASS,
  postClipHostWindowAction,
  queryClipHostNativeTitlebarDragSupport,
  subscribeClipHostWindowState
} from "../core/clipHostWindowBridge";
import { executeClipHostVerb } from "../core/clipHostVerbClient";
import { requestMainHostOpenRoute } from "../core/mainHostChrome";
import { useDevPreviewSimulatedWindowDrag } from "./DevPreviewSimulatedWindow";
import { ClipListItemFaIcon, faLightCloud, faLightListOl } from "./clipListItemFaIcons";

function TitleBarIcon({ icon }: { icon: string }): JSX.Element {
  switch (icon) {
    case "back":
      return (
        <svg viewBox="0 0 320 512" width="14" height="14" aria-hidden>
          <path
            fill="currentColor"
            d="M34.52 239.03L228.87 44.69c9.37-9.37 24.57-9.37 33.94 0l22.67 22.67c9.36 9.36 9.37 24.52.04 33.9L131.49 256l154.02 154.75c9.34 9.38 9.32 24.54-.04 33.9l-22.67 22.67c-9.37 9.37-24.57 9.37-33.94 0L34.52 272.97c-9.37-9.37-9.37-24.57 0-33.94z"
          />
        </svg>
      );
    case "close":
      return (
        <svg viewBox="0 0 352 512" width="14" height="14" aria-hidden>
          <path
            fill="currentColor"
            d="M193.94 256L296.5 153.44l21.15-21.15c3.12-3.12 3.12-8.19 0-11.31l-22.63-22.63c-3.12-3.12-8.19-3.12-11.31 0L160 222.06 36.29 98.34c-3.12-3.12-8.19-3.12-11.31 0L2.34 120.97c-3.12 3.12-3.12 8.19 0 11.31L126.06 256 2.34 379.71c-3.12 3.12-3.12 8.19 0 11.31l22.63 22.63c3.12 3.12 8.19 3.12 11.31 0L160 289.94 262.56 392.5l21.15 21.15c3.12 3.12 8.19 3.12 11.31 0l22.63-22.63c3.12-3.12 3.12-8.19 0-11.31L193.94 256z"
          />
        </svg>
      );
    case "collapse":
    case "collapse-expanded":
      return (
        <svg viewBox="0 0 448 512" width="14" height="14" aria-hidden className="clip-host-titlebar-icon-collapse">
          <path
            fill="currentColor"
            d={
              icon === "collapse-expanded"
                ? "M4.465 366.475l7.07 7.071c4.686 4.686 12.284 4.686 16.971 0L224 178.053l195.494 195.493c4.686 4.686 12.284 4.686 16.971 0l7.07-7.071c4.686-4.686 4.686-12.284 0-16.97l-211.05-211.051c-4.686-4.686-12.284-4.686-16.971 0L4.465 349.505c-4.687 4.686-4.687 12.284 0 16.97z"
                : "M443.5 162.6l-7.1-7.1c-4.7-4.7-12.3-4.7-17 0L224 351 28.5 155.5c-4.7-4.7-12.3-4.7-17 0l-7.1 7.1c-4.7 4.7-4.7 12.3 0 17l211 211.1c4.7 4.7 12.3 4.7 17 0l211-211.1c4.8-4.7 4.8-12.3.1-17z"
            }
          />
        </svg>
      );
    case "pin":
      return (
        <svg viewBox="0 0 384 512" width="14" height="14" aria-hidden>
          <path
            fill="currentColor"
            d="M300.8 203.9L290.7 128H328c13.2 0 24-10.8 24-24V24c0-13.2-10.8-24-24-24H56C42.8 0 32 10.8 32 24v80c0 13.2 10.8 24 24 24h37.3l-10.1 75.9C34.9 231.5 0 278.4 0 335.2c0 8.8 7.2 16 16 16h160V472c0 .7.1 1.3.2 1.9l8 32c2 8 13.5 8.1 15.5 0l8-32c.2-.6.2-1.3.2-1.9V351.2h160c8.8 0 16-7.2 16-16 .1-56.8-34.8-103.7-83.1-131.3zM33.3 319.2c6.8-42.9 39.6-76.4 79.5-94.5L128 96H64V32h256v64h-64l15.3 128.8c40 18.2 72.7 51.8 79.5 94.5H33.3z"
          />
        </svg>
      );
    case "pause":
      return (
        <svg viewBox="0 0 384 512" width="14" height="14" aria-hidden>
          <path
            fill="currentColor"
            d="M48 479h96c26.5 0 48-21.5 48-48V79c0-26.5-21.5-48-48-48H48C21.5 31 0 52.5 0 79v352c0 26.5 21.5 48 48 48zm272 0h96c26.5 0 48-21.5 48-48V79c0-26.5-21.5-48-48-48h-96c-26.5 0-48 21.5-48 48v352c0 26.5 21.5 48 48 48z"
          />
        </svg>
      );
    case "play":
      return (
        <svg viewBox="0 0 448 512" width="14" height="14" aria-hidden>
          <path
            fill="currentColor"
            d="M424.4 214.7L72.4 6.6C43.8-10.3 0 6.1 0 47.9V464c0 37.5 40.7 60.1 72.4 41.3l352-208c31.4-18.5 31.5-64.1 0-82.6z"
          />
        </svg>
      );
    case "cloud-sync":
      return <ClipListItemFaIcon glyph={faLightCloud} size={14} className="clip-host-titlebar-fa" />;
    case "super-menu":
      return <ClipListItemFaIcon glyph={faLightListOl} size={14} className="clip-host-titlebar-fa" />;
    case "settings":
      // FontAwesome5 Light_Cog — keep in sync with IntelliTools.IconPathData / fa:Light_Cog
      return (
        <svg viewBox="0 0 512 512" width="14" height="14" aria-hidden>
          <path
            fill="currentColor"
            d="M482.696 299.276l-32.61-18.827a195.168 195.168 0 0 0 0-48.899l32.61-18.827c9.576-5.528 14.195-16.902 11.046-27.501-11.214-37.749-31.175-71.728-57.535-99.595-7.634-8.07-19.817-9.836-29.437-4.282l-32.562 18.798a194.125 194.125 0 0 0-42.339-24.48V38.049c0-11.13-7.652-20.804-18.484-23.367-37.644-8.909-77.118-8.91-114.77 0-10.831 2.563-18.484 12.236-18.484 23.367v37.614a194.101 194.101 0 0 0-42.339 24.48L105.23 81.345c-9.621-5.554-21.804-3.788-29.437 4.282-26.36 27.867-46.321 61.847-57.535 99.595-3.149 10.599 1.47 21.972 11.046 27.501l32.61 18.827a195.168 195.168 0 0 0 0 48.899l-32.61 18.827c-9.576 5.528-14.195 16.902-11.046 27.501 11.214 37.748 31.175 71.728 57.535 99.595 7.634 8.07 19.817 9.836 29.437 4.283l32.562-18.798a194.08 194.08 0 0 0 42.339 24.479v37.614c0 11.13 7.652 20.804 18.484 23.367 37.645 8.909 77.118 8.91 114.77 0 10.831-2.563 18.484-12.236 18.484-23.367v-37.614a194.138 194.138 0 0 0 42.339-24.479l32.562 18.798c9.62 5.554 21.803 3.788 29.437-4.283 26.36-27.867 46.321-61.847 57.535-99.595 3.149-10.599-1.47-21.972-11.046-27.501zm-65.479 100.461l-46.309-26.74c-26.988 23.071-36.559 28.876-71.039 41.059v53.479a217.145 217.145 0 0 1-87.738 0v-53.479c-33.621-11.879-43.355-17.395-71.039-41.059l-46.309 26.74c-19.71-22.09-34.689-47.989-43.929-75.958l46.329-26.74c-6.535-35.417-6.538-46.644 0-82.079l-46.329-26.74c9.24-27.969 24.22-53.869 43.929-75.969l46.309 26.76c27.377-23.434 37.063-29.065 71.039-41.069V44.464a216.79 216.79 0 0 1 87.738 0v53.479c33.978 12.005 43.665 17.637 71.039 41.069l46.309-26.76c19.709 22.099 34.689 47.999 43.929 75.969l-46.329 26.74c6.536 35.426 6.538 46.644 0 82.079l46.329 26.74c-9.24 27.968-24.219 53.868-43.929 75.957zM256 160c-52.935 0-96 43.065-96 96s43.065 96 96 96 96-43.065 96-96-43.065-96-96-96zm0 160c-35.29 0-64-28.71-64-64s28.71-64 64-64 64 28.71 64 64-28.71 64-64 64z"
          />
        </svg>
      );
    default:
      return <span className="clip-host-titlebar-icon-fallback">{icon.slice(0, 1)}</span>;
  }
}

function resolveToggleChecked(
  id: string,
  spec: ClipHostTitleBarButtonSpec,
  hostState: ClipHostWindowStateDetail | null
): boolean {
  if (spec.checked !== undefined) {
    return spec.checked;
  }
  if (!hostState) {
    return false;
  }
  switch (id) {
    case "pin":
      return hostState.isPinned === true;
    case "collapse":
      return hostState.isCollapsed === true;
    case "pause":
      return hostState.isMonitorPaused === true;
    default:
      return false;
  }
}

export function ClipHostTitleBar(): JSX.Element | null {
  const location = useLocation();
  const navigate = useNavigate();
  const pathname = location.pathname || "/";
  const panelHostSearch = location.search || "";
  const panelHostChrome = isPanelHostTitleBarRoute(pathname);
  const panelSubChromeView = isPanelHostSubChromeRoute(pathname);
  const appHostChrome = isAppHostTitleBarRoute(pathname) && !panelHostChrome;
  const mainHostChrome = isMainHostTitleBarRoute(pathname);
  const [chromeSpec, setChromeSpec] = useState<ClipHostTitleBarChromeSpec>(() => {
    syncClipHostTitleBarRoute(pathname);
    return computeClipHostTitleBarChrome(pathname);
  });
  const [hostState, setHostState] = useState<ClipHostWindowStateDetail | null>(null);
  const [mainHostSearchQuery, setMainHostSearchQueryState] = useState(() => getMainHostSearchQuery());
  const titleBarLeftRef = useRef<HTMLDivElement | null>(null);
  const titleBarRightRef = useRef<HTMLDivElement | null>(null);
  const titleBarHeaderRef = useRef<HTMLElement | null>(null);
  const navMeasureRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    syncClipHostTitleBarRoute(pathname);
  }, [pathname]);

  useEffect(() => {
    const applyChromeLayout = (
      titleBarHeightPx = CLIP_HOST_TITLE_BAR_HEIGHT_PX,
      topSafePaddingPx = CLIP_HOST_WINDOW_TOP_SAFE_PX
    ) => {
      document.documentElement.style.setProperty("--clip-host-title-bar-height", `${titleBarHeightPx}px`);
      document.documentElement.style.setProperty("--clip-host-window-top-safe", `${topSafePaddingPx}px`);
      document.documentElement.classList.add("clip-host-extended-titlebar");
    };

    applyChromeLayout();

    const onLayout = (event: Event) => {
      const detail = (event as CustomEvent<{ titleBarHeight?: number; topSafePadding?: number }>).detail;
      if (!detail) {
        return;
      }

      const titleBarHeight =
        typeof detail.titleBarHeight === "number" && Number.isFinite(detail.titleBarHeight)
          ? detail.titleBarHeight
          : CLIP_HOST_TITLE_BAR_HEIGHT_PX;
      const topSafePadding =
        typeof detail.topSafePadding === "number" && Number.isFinite(detail.topSafePadding)
          ? detail.topSafePadding
          : CLIP_HOST_WINDOW_TOP_SAFE_PX;
      applyChromeLayout(titleBarHeight, topSafePadding);
    };

    window.addEventListener("clip-host-titlebar-layout", onLayout);
    return () => window.removeEventListener("clip-host-titlebar-layout", onLayout);
  }, []);

  useEffect(() => {
    if (!isClipHostTitleBarDevPreview()) {
      return;
    }

    const panelHostRoute = isPanelHostTitleBarRoute(pathname);
    const appHostRoute = isAppHostTitleBarRoute(pathname);
    const mainHostRoute = isMainHostTitleBarRoute(pathname);
    setHostState((prev) => ({
      host: panelHostRoute ? "panel" : mainHostRoute ? "main" : appHostRoute ? "app" : "clipboard",
      isPinned: prev?.isPinned === true,
      isCollapsed: prev?.isCollapsed === true,
      isMonitorPaused: prev?.isMonitorPaused === true
    }));
  }, [pathname]);

  useEffect(() => subscribeClipHostWindowState(setHostState), []);

  useEffect(() => subscribeMainHostSearchQuery(setMainHostSearchQueryState), []);

  useEffect(
    () =>
      subscribeClipHostTitleBarResolved((_path, spec) => {
        setChromeSpec(spec);
      }),
    []
  );

  const titleBarPointerDownShouldDefer = useCallback((target: EventTarget | null): boolean => {
    const el = target instanceof Element ? target : null;
    if (!el) {
      return false;
    }
    return Boolean(
      el.closest(
        "button,a,input,select,textarea,[role='button'],.clip-host-titlebar-nav-link,.clip-host-titlebar-btn"
      )
    );
  }, []);

  const stopTitleBarControlPointer = useCallback((ev: ReactPointerEvent<HTMLElement>) => {
    ev.stopPropagation();
  }, []);

  const beginDevPreviewWindowDrag = useDevPreviewSimulatedWindowDrag();

  const onTitleBarPointerDown = useCallback(
    (ev: ReactPointerEvent<HTMLDivElement>) => {
      if (ev.button !== 0) {
        return;
      }
      if (titleBarPointerDownShouldDefer(ev.target)) {
        return;
      }
      if (beginDevPreviewWindowDrag) {
        ev.preventDefault();
        beginDevPreviewWindowDrag(ev.clientX, ev.clientY, ev.pointerId);
        return;
      }
      beginClipHostWindowDragMove(
        {
          clientX: ev.clientX,
          clientY: ev.clientY,
          devicePixelRatio: window.devicePixelRatio || 1
        },
        ev.target
      );
    },
    [beginDevPreviewWindowDrag, titleBarPointerDownShouldDefer]
  );

  const onRightButtonClick = useCallback(
    (btn: ClipHostTitleBarButtonSpec) => {
      if (btn.id === "cloud-sync") {
        navigate(buildPanelHostRoute(PANEL_CLOUD_SYNC_ROUTE, panelHostSearch));
        return;
      }
      const checked = resolveToggleChecked(btn.id, btn, hostState);
      switch (btn.id) {
        case "back":
          if (panelSubChromeView) {
            if (window.history.length > 1) {
              navigate(-1);
            } else {
              navigate(buildPanelHostRoute("/panel", panelHostSearch));
            }
            return;
          }
          if (appHostChrome) {
            if (hostState?.host === "app" || hostState?.host === "settings") {
              if (window.history.length > 1) {
                navigate(-1);
              } else if (pathname !== APP_HOST_SETTINGS_ROUTE) {
                navigate(APP_HOST_SETTINGS_ROUTE);
              }
              return;
            }

            navigate("/clipboard");
            postClipboardHostChrome("/clipboard", false);
            return;
          }
          if (mainHostChrome) {
            if (isMainHostSettingsRoute(pathname)) {
              navigate(MAIN_HOST_HOME_ROUTE);
              return;
            }
            if (window.history.length > 1) {
              navigate(-1);
              return;
            }
            navigate(MAIN_HOST_HOME_ROUTE);
            return;
          }
          if (panelHostChrome) {
            postPanelHostCommand("back");
          }
          return;
        case "settings":
          if (hostState?.host === "panel") {
            navigate(buildPanelHostRoute(PANEL_SETTINGS_ROUTE, panelHostSearch));
          }
          return;
        case "close":
          if (panelHostChrome) {
            postPanelHostCommand("close");
          } else {
            postClipHostWindowAction("hide");
          }
          return;
        case "pin":
          postClipHostWindowAction("setPinned", !checked);
          return;
        case "collapse":
          postClipHostWindowAction("setCollapsed", !checked);
          return;
        case "pause":
          postClipHostWindowAction("setMonitorPaused", !checked);
          return;
        case "super-menu":
          if (isClipHostTitleBarDevPreview()) {
            navigate("/overlay/super-menu");
          }
          void executeClipHostVerb("menu super");
          return;
        default:
          return;
      }
    },
    [hostState, navigate, panelHostChrome, panelHostSearch, panelSubChromeView, appHostChrome, mainHostChrome, pathname]
  );

  const rightButtons = useMemo(() => {
    const list = chromeSpec.rightButtons ?? [];
    return list.map((btn) => {
      if (btn.id === "collapse" && hostState) {
        return { ...btn, checked: hostState.isCollapsed === true };
      }
      if (btn.id === "pin" && hostState) {
        return { ...btn, checked: hostState.isPinned === true };
      }
      if (btn.id === "pause" && hostState) {
        return { ...btn, checked: hostState.isMonitorPaused === true };
      }
      return btn;
    });
  }, [chromeSpec.rightButtons, hostState]);

  const showNav = chromeSpec.showNav === true;
  const showMainHostSearch = chromeSpec.showMainHostSearch === true;
  const canGoBack = chromeSpec.canGoBack === true;
  const showAppHostNav = appHostChrome || hostState?.host === "app";
  const showMainHostNav = mainHostChrome;
  const showBackButton = canGoBack || showAppHostNav;

  const onNavItemActivate = useCallback(
    (item: Pick<ClipHostTitleBarNavItem, "to"> & { id?: string }) => {
      if (showMainHostNav) {
        navigate(item.to);
        return;
      }
      const navId = item.id ?? "";
      const previewChrome = isClipHostTitleBarDevPreview();
      if (navId === "settings") {
        if (previewChrome) {
          navigate(MAIN_HOST_SETTINGS_ROUTE);
        } else {
          requestMainHostOpenRoute(MAIN_HOST_SETTINGS_ROUTE);
        }
        return;
      }
      if (navId === "docs") {
        if (previewChrome) {
          navigate(MAIN_HOST_DOCS_ROUTE);
        } else {
          requestMainHostOpenRoute(MAIN_HOST_DOCS_ROUTE);
        }
        return;
      }
      navigate(item.to);
      if (!showAppHostNav) {
        postClipboardHostChrome(item.to, false);
      }
    },
    [navigate, showAppHostNav, showMainHostNav]
  );

  const fittedMainHostNavItems = useClipHostTitleBarNavFit(
    titleBarHeaderRef,
    titleBarLeftRef,
    titleBarRightRef,
    navMeasureRef,
    MAIN_HOST_TITLEBAR_NAV,
    pathname
  );
  const fittedClipboardNavItems = useClipHostTitleBarNavFit(
    titleBarHeaderRef,
    titleBarLeftRef,
    titleBarRightRef,
    navMeasureRef,
    CLIPBOARD_HOST_NAV_ITEMS,
    pathname
  );
  const visibleNavItems = showMainHostNav
    ? fittedMainHostNavItems
    : showAppHostNav
      ? APP_HOST_NAV_ITEMS
      : fittedClipboardNavItems;
  const titleText = chromeSpec.title?.trim() ? chromeSpec.title : "";
  const mainHostContextLabel = mainHostChrome && !showNav ? resolveMainHostTitleBarContextLabel(pathname) : "";

  const onMainHostSearchChange = useCallback(
    (value: string) => {
      setMainHostSearchQuery(value);
      if (!value.trim() || isMainHostSettingsRoute(pathname)) {
        return;
      }
      navigate(`${MAIN_HOST_SETTINGS_ROUTE}/global`);
    },
    [navigate, pathname]
  );
  const devPreviewChrome = isClipHostTitleBarDevPreview();
  const mockChrome = devPreviewChrome || (isClipHostTitleBarMockEnabled() && !isClipHostWebView());
  const tauriHost = isTauriClipHost();
  const loadHint = devPreviewChrome
    ? undefined
    : (chromeSpec.frontendLoadHint ?? hostState?.frontendLoadHint);

  useEffect(() => {
    if (!tauriHost) {
      return;
    }
    document.documentElement.classList.add("clip-host-tauri");
    document.documentElement.setAttribute("data-cliphost-host", "tauri");
  }, [tauriHost]);

  useEffect(() => {
    if (!tauriHost || devPreviewChrome) {
      return;
    }
    const root = document.documentElement as HTMLElement & { __clipHostNativeDragRegionsOwner?: object };
    const owner = {};
    const windowLabel = readHostBootWindowLabel();
    let disposed = false;
    void queryClipHostNativeTitlebarDragSupport().then((supported) => {
      if (disposed || !supported || !isTauriClipHost() || readHostBootWindowLabel() !== windowLabel || document.documentElement !== root) {
        return;
      }
      root.__clipHostNativeDragRegionsOwner = owner;
      root.classList.add(CLIP_HOST_NATIVE_DRAG_REGIONS_CLASS);
    });
    return () => {
      disposed = true;
      if (root.__clipHostNativeDragRegionsOwner === owner) {
        root.classList.remove(CLIP_HOST_NATIVE_DRAG_REGIONS_CLASS);
        delete root.__clipHostNativeDragRegionsOwner;
      }
    };
  }, [tauriHost, devPreviewChrome]);

  if (!isClipHostTitleBarVisible()) {
    return null;
  }

  return (
    <header
      ref={titleBarHeaderRef}
      className={`clip-host-titlebar clip-host-titlebar--draggable${mockChrome ? " clip-host-titlebar--mock" : ""}${hostState?.isCollapsed === true ? " is-collapsed" : ""}`}
      onPointerDown={onTitleBarPointerDown}
    >
      <div className="clip-host-titlebar-left" ref={titleBarLeftRef}>
        {showBackButton ? (
          <button
            type="button"
            className="clip-host-titlebar-btn"
            title="返回"
            aria-label="返回"
            onPointerDown={stopTitleBarControlPointer}
            onClick={() => onRightButtonClick({ id: "back", kind: "action", icon: "back" })}
          >
            <TitleBarIcon icon="back" />
          </button>
        ) : null}
        {mainHostContextLabel ? (
          <span className="clip-host-titlebar-context-label">{mainHostContextLabel}</span>
        ) : null}
        {showNav ? (
          <>
            <div ref={navMeasureRef} className="clip-host-titlebar-nav-measure" aria-hidden>
              {(showMainHostNav ? MAIN_HOST_TITLEBAR_NAV : CLIPBOARD_HOST_NAV_ITEMS).map((item) => (
                <span
                  key={item.id}
                  data-nav-measure-id={item.id}
                  className="clip-host-titlebar-nav-link"
                >
                  {item.label}
                </span>
              ))}
            </div>
            <nav
              className="clip-host-titlebar-nav"
              aria-label="页面导航"
              onPointerDown={stopTitleBarControlPointer}
            >
              {visibleNavItems.map((item) => {
                const navItemId = "id" in item ? item.id : "";
                const settingsTabActive =
                  showMainHostNav && navItemId === "settings" && isMainHostSettingsRoute(pathname);
                return (
                <NavLink
                  key={navItemId || item.to}
                  to={item.to}
                  end={showMainHostNav && navItemId === "home"}
                  className={({ isActive }) =>
                    isActive || settingsTabActive
                      ? "clip-host-titlebar-nav-link is-active"
                      : "clip-host-titlebar-nav-link"
                  }
                  onPointerDown={stopTitleBarControlPointer}
                  onClick={(e) => {
                    e.preventDefault();
                    onNavItemActivate({ id: navItemId, to: item.to });
                  }}
                >
                  {item.label}
                </NavLink>
              );
              })}
              {loadHint ? <span className="clip-host-titlebar-load-hint">{loadHint}</span> : null}
            </nav>
          </>
        ) : null}
      </div>
      <div className="clip-host-titlebar-center">
        {showMainHostSearch ? (
          <>
            {/* The search fills the center slot; keep caption gutters beside it. */}
            <span className="clip-host-titlebar-drag" aria-hidden />
            <FilterBox
              value={mainHostSearchQuery}
              onValueChange={onMainHostSearchChange}
              placeholder="搜索设置项…"
              title="搜索全部配置项；双击输入框清空"
              className="clip-host-titlebar-search-input"
              clearOnDoubleClick
            />
            <span className="clip-host-titlebar-drag" aria-hidden />
          </>
        ) : titleText ? (
          <span className="clip-host-titlebar-title" title={titleText}>
            {titleText}
          </span>
        ) : (
          <span className="clip-host-titlebar-drag" aria-hidden />
        )}
      </div>
      <div className="clip-host-titlebar-right" ref={titleBarRightRef}>
        {rightButtons.map((btn) => {
          const checked = btn.kind === "toggle" ? resolveToggleChecked(btn.id, btn, hostState) : false;
          let icon = btn.icon;
          if (btn.id === "collapse" && checked) {
            icon = "collapse-expanded";
          } else if (btn.id === "pause" && checked) {
            icon = "play";
          }
          const pauseTooltip =
            btn.id === "pause"
              ? checked
                ? "恢复剪贴板采集"
                : "暂停剪贴板采集"
              : btn.tooltip;
          const tooltip = pauseTooltip;
          return (
            <button
              key={btn.id}
              type="button"
              className={
                btn.kind === "toggle" && checked
                  ? "clip-host-titlebar-btn is-checked"
                  : "clip-host-titlebar-btn"
              }
              title={tooltip}
              aria-label={tooltip ?? btn.id}
              disabled={btn.enabled === false}
              onPointerDown={stopTitleBarControlPointer}
              onClick={() => onRightButtonClick(btn)}
            >
              <TitleBarIcon icon={icon === "collapse-expanded" ? "collapse" : icon} />
            </button>
          );
        })}
      </div>
    </header>
  );
}
