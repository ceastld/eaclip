import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import type { ClipItemDto, ClipPinOverlayStatusDto } from "../core/apiClient";
import { clipApi } from "../core/apiClient";
import { CeaClipThemeChangeEvent } from "../core/clipThemePalette";
import { applyUiThemeModeToDocument } from "../core/uiThemeMode";
import { QuickPasteDetailPreview, resolveQuickPastePreviewMode } from "./QuickPasteDetailPreview";
import { QuickPasteItemRow } from "./QuickPasteItemRow";
import {
  postQuickPastePlacementReady
} from "../core/clipHostWindowBridge";
import { isDevPreviewShellEnabled } from "../core/clipHostEnvironment";
import { getQuickPasteDisplayIndex, stepQuickPasteActiveIndex } from "../core/quickPasteDisplayIndex";
import type { QuickPasteArmedAction } from "../core/quickPasteArmedAction";
import { deserializeQuickPasteArmedActionFromState, armedActionFromRowAction } from "../core/quickPasteArmedAction";
import { listQuickPasteRowActions, parseQuickPasteRowActionsConfig, type QuickPasteRowActionsConfig } from "../core/quickPasteRowActions";
import { resolveDefaultPinOverlayProvider } from "../core/quickPastePinOverlay";
import { buildQuickPasteDevPreviewState } from "./quickPasteDevPreview";

type QuickPasteStateDetail = {
  visible?: boolean;
  activeIndex?: number;
  hoverCancel?: boolean;
  items?: ClipItemDto[];
  totalCount?: number;
  anchorScreenX?: number;
  anchorScreenY?: number;
  panelWidthPx?: number;
  panelHeightPx?: number;
  previewWidthPx?: number;
  previewOnLeft?: boolean;
  clusterOffsetLeftPx?: number;
  clusterOffsetTopPx?: number;
  workAreaLeftPx?: number;
  workAreaTopPx?: number;
  workAreaWidthPx?: number;
  workAreaHeightPx?: number;
  overlayLeftPx?: number;
  overlayTopPx?: number;
  overlayWidthPx?: number;
  overlayHeightPx?: number;
  hostDpiScaleX?: number;
  stateRevision?: number;
  sessionRevision?: number;
  armedItemId?: string | null;
  armedKind?: "pin" | "simulate" | "open" | null;
  pinProvider?: "snipaste" | "pixpin";
  openTargetKind?: "uri" | "path";
  openTargetValue?: string;
  shortcut1Action?: string | null;
  shortcut2Action?: string | null;
  actionKeyLabels?: readonly string[];
  enableDeleteShortcut?: boolean;
  overlayHint?: string;
  fifoArmed?: boolean;
  fifoBanner?: string;
  snipasteAvailable?: boolean;
  pixPinAvailable?: boolean;
};

type AnchorContext = {
  cursorX: number;
  cursorY: number;
  workWidth: number;
  workHeight: number;
  pixelsPerDip: number;
};

type ComputedListPlacement = {
  left: number;
  top: number;
  previewOnLeft: boolean;
};

const CURSOR_GAP_PX = 12;
const CLUSTER_GAP_PX = 8;
const EDGE_SAFE_PX = 14;
const WINDOW_CLUSTER_MARGIN_DIP = 16;
const OFF_SCREEN_PX = -10000;
/** Stable hint for preview side / host window sizing — not measured preview width. */
const PREVIEW_WIDTH_PLACEMENT_HINT_PX = 400;

function isBoundedOverlayMode(detail: QuickPasteStateDetail): boolean {
  return typeof detail.overlayWidthPx === "number" && detail.overlayWidthPx > 0;
}

function hostPixelsPerDip(): number {
  const ppd = (window as Window & { __INTELLITOOLS_HOST_PIXELS_PER_DIP?: number })
    .__INTELLITOOLS_HOST_PIXELS_PER_DIP;
  return typeof ppd === "number" && ppd > 0 ? ppd : 1;
}

/** Physical screen px → WebView DIP (WPF dpi/96) for bounded overlay placement from host. */
function resolveHostDpiScaleX(detail?: QuickPasteStateDetail | null): number {
  const scale = detail?.hostDpiScaleX;
  if (typeof scale === "number" && scale > 0) {
    return scale;
  }
  return hostPixelsPerDip();
}

function resolveAnchorContext(
  detail: QuickPasteStateDetail,
  overlayWidthPx: number,
  overlayHeightPx: number
): AnchorContext | null {
  const anchorX = detail.anchorScreenX;
  const anchorY = detail.anchorScreenY;
  const workLeft = detail.workAreaLeftPx;
  const workTop = detail.workAreaTopPx;
  if (
    typeof anchorX !== "number" ||
    typeof anchorY !== "number" ||
    typeof workLeft !== "number" ||
    typeof workTop !== "number"
  ) {
    return null;
  }

  const ppd = resolveHostDpiScaleX(detail);
  const bounded = isBoundedOverlayMode(detail);
  const originLeftPx = bounded
    ? (detail.overlayLeftPx ?? workLeft)
    : workLeft;
  const originTopPx = bounded
    ? (detail.overlayTopPx ?? workTop)
    : workTop;
  const workWidthPx = bounded
    ? (typeof detail.overlayWidthPx === "number" && detail.overlayWidthPx > 0
        ? detail.overlayWidthPx
        : overlayWidthPx * ppd)
    : typeof detail.workAreaWidthPx === "number" && detail.workAreaWidthPx > 0
      ? detail.workAreaWidthPx
      : overlayWidthPx * ppd;
  const workHeightPx = bounded
    ? (typeof detail.overlayHeightPx === "number" && detail.overlayHeightPx > 0
        ? detail.overlayHeightPx
        : overlayHeightPx * ppd)
    : typeof detail.workAreaHeightPx === "number" && detail.workAreaHeightPx > 0
      ? detail.workAreaHeightPx
      : overlayHeightPx * ppd;

  return {
    cursorX: (anchorX - originLeftPx) / ppd,
    cursorY: (anchorY - originTopPx) / ppd,
    workWidth: workWidthPx / ppd,
    workHeight: workHeightPx / ppd,
    pixelsPerDip: ppd
  };
}

function resolvePreviewWidthPlacementHint(
  detail: QuickPasteStateDetail,
  dpiScaleX: number
): number {
  const hostPx = detail.previewWidthPx;
  if (typeof hostPx === "number" && hostPx > 0) {
    return hostPx / dpiScaleX;
  }
  return PREVIEW_WIDTH_PLACEMENT_HINT_PX;
}

function computeListPlacement(params: {
  cursorX: number;
  cursorY: number;
  workWidth: number;
  workHeight: number;
  listWidth: number;
  listHeight: number;
  previewWidthHint: number;
}): ComputedListPlacement {
  const { cursorX, cursorY, workWidth, workHeight, listWidth, listHeight, previewWidthHint } = params;
  const safe = EDGE_SAFE_PX;
  const cursorGap = CURSOR_GAP_PX;
  const clusterGap = CLUSTER_GAP_PX;

  const preferListOnRight = cursorX >= workWidth / 2;

  let listLeft = preferListOnRight ? cursorX - listWidth - cursorGap : cursorX + cursorGap;
  if (listLeft + listWidth > workWidth - safe) {
    listLeft = cursorX - listWidth - cursorGap;
  }
  if (listLeft < safe) {
    listLeft = cursorX + cursorGap;
  }
  listLeft = Math.max(safe, Math.min(listLeft, workWidth - listWidth - safe));

  const listAnchorRight = listLeft + listWidth / 2 > workWidth / 2;

  let listTop = cursorY + cursorGap;
  if (listTop + listHeight > workHeight - safe) {
    listTop = cursorY - listHeight - cursorGap;
  }
  listTop = Math.max(safe, Math.min(listTop, workHeight - listHeight - safe));

  let previewOnLeft = false;
  if (previewWidthHint > 0) {
    const spaceRightOfList = workWidth - safe - (listLeft + listWidth + clusterGap);
    const spaceLeftOfList = listLeft - clusterGap - safe;

    if (listAnchorRight) {
      previewOnLeft = spaceLeftOfList >= previewWidthHint || spaceLeftOfList >= spaceRightOfList;
    } else if (spaceRightOfList >= previewWidthHint && spaceLeftOfList >= previewWidthHint) {
      previewOnLeft = spaceLeftOfList > spaceRightOfList;
    } else if (spaceRightOfList >= previewWidthHint) {
      previewOnLeft = false;
    } else if (spaceLeftOfList >= previewWidthHint) {
      previewOnLeft = true;
    } else {
      previewOnLeft = spaceLeftOfList > spaceRightOfList;
    }
  }

  return { left: listLeft, top: listTop, previewOnLeft };
}

function resolveBoundedListPlacement(
  detail: QuickPasteStateDetail,
  dpiScaleX: number
): ComputedListPlacement {
  const previewOnLeft = detail.previewOnLeft === true;
  const clusterLeftDip =
    typeof detail.clusterOffsetLeftPx === "number"
      ? detail.clusterOffsetLeftPx / dpiScaleX
      : WINDOW_CLUSTER_MARGIN_DIP;
  const clusterTopDip =
    typeof detail.clusterOffsetTopPx === "number"
      ? detail.clusterOffsetTopPx / dpiScaleX
      : WINDOW_CLUSTER_MARGIN_DIP;
  const hostPreviewWidthDip = resolvePreviewWidthPlacementHint(detail, dpiScaleX);
  const listLeftDip =
    previewOnLeft && hostPreviewWidthDip > 0
      ? clusterLeftDip + hostPreviewWidthDip + CLUSTER_GAP_PX
      : clusterLeftDip;

  return { left: listLeftDip, top: clusterTopDip, previewOnLeft };
}

/** Transparent overlay route for QuickClipboard-style quick paste preview. */
export function QuickPasteOverlayPage(): JSX.Element | null {
  const [visible, setVisible] = useState(false);
  const [activeIndex, setActiveIndex] = useState(0);
  const [hoverCancel, setHoverCancel] = useState(false);
  const [items, setItems] = useState<readonly ClipItemDto[]>([]);
  const [anchorContext, setAnchorContext] = useState<AnchorContext | null>(null);
  const [computedPlacement, setComputedPlacement] = useState<ComputedListPlacement | null>(null);
  const [placementReady, setPlacementReady] = useState(false);
  const [previewOffsetY, setPreviewOffsetY] = useState(0);
  const [armedAction, setArmedAction] = useState<QuickPasteArmedAction | null>(null);
  const [rowActionsConfig, setRowActionsConfig] = useState<QuickPasteRowActionsConfig>(
    parseQuickPasteRowActionsConfig(null)
  );
  const [overlayHint, setOverlayHint] = useState(
    "按 1/2 选择操作 · D 删除 · E 粘贴并回车 · F 连续粘贴 · Esc 取消 · 松开 Alt 执行 · ` 下一条 / Q 上一条"
  );
  const [fifoBanner, setFifoBanner] = useState<string | null>(null);
  const [pinOverlayStatus, setPinOverlayStatus] = useState<ClipPinOverlayStatusDto>({
    snipasteAvailable: false,
    pixPinAvailable: false
  });
  const pinProvider = useMemo(() => {
    const resolved = resolveDefaultPinOverlayProvider(pinOverlayStatus);
    if (resolved) {
      return resolved;
    }
    if (isDevPreviewShellEnabled()) {
      return "snipaste" as const;
    }
    return null;
  }, [pinOverlayStatus]);
  const rootRef = useRef<HTMLDivElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const previewSlotRef = useRef<HTMLDivElement>(null);
  const clusterRef = useRef<HTMLDivElement>(null);
  const layoutSnapshotRef = useRef({ previewOffsetY: 0, listPlacementKey: "" });
  const stateRevisionRef = useRef(0);
  const placementSessionRevisionRef = useRef(0);
  const placementReadySentRef = useRef("");
  const hostAnchorDetailRef = useRef<QuickPasteStateDetail>({});
  const wasVisibleRef = useRef(false);

  const clearArmedAction = useCallback((): void => {
    setArmedAction(null);
  }, []);

  const armActionFromDevKeyboard = useCallback((action: QuickPasteArmedAction): void => {
    setArmedAction(action);
    if (isDevPreviewShellEnabled()) {
      console.log("[quick-paste] armed", action);
    }
  }, []);

  const parkClusterOffScreen = useCallback((): void => {
    const cluster = clusterRef.current;
    if (!cluster) {
      return;
    }

    cluster.style.left = `${OFF_SCREEN_PX}px`;
    cluster.style.top = `${OFF_SCREEN_PX}px`;
    cluster.style.visibility = "hidden";
  }, []);

  const resetPlacementForNewSession = useCallback((revision: number): void => {
    console.log("[QuickPasteOverlay] resetPlacementForNewSession revision=", revision);
    placementSessionRevisionRef.current = revision;
    placementReadySentRef.current = "";
    layoutSnapshotRef.current = { previewOffsetY: 0, listPlacementKey: "" };
    parkClusterOffScreen();
    setPreviewOffsetY(0);
    setComputedPlacement(null);
    setPlacementReady(false);
    clearArmedAction();
  }, [clearArmedAction, parkClusterOffScreen]);

  const applyLayoutState = useCallback(
    (next: {
      previewOffsetY: number;
      placement: ComputedListPlacement | null;
      listPlacementKey: string;
    }): void => {
      const prev = layoutSnapshotRef.current;
      const offsetChanged = Math.abs(prev.previewOffsetY - next.previewOffsetY) > 0.5;
      const placementChanged = prev.listPlacementKey !== next.listPlacementKey;
      if (!offsetChanged && !placementChanged) {
        return;
      }

      layoutSnapshotRef.current = {
        previewOffsetY: next.previewOffsetY,
        listPlacementKey: next.listPlacementKey
      };
      if (offsetChanged) {
        setPreviewOffsetY(next.previewOffsetY);
      }
      if (placementChanged) {
        setComputedPlacement(next.placement);
      }
    },
    []
  );

  const computePreviewOffsetY = useCallback((): number => {
    const panel = panelRef.current;
    const previewSlot = previewSlotRef.current;
    const activeEl = panel?.querySelector<HTMLElement>(".quick-paste-overlay-item--active");
    if (!panel || !activeEl) {
      return 0;
    }

    const panelRect = panel.getBoundingClientRect();
    const rowRect = activeEl.getBoundingClientRect();
    const previewHeight = previewSlot?.getBoundingClientRect().height ?? rowRect.height;

    let offsetY = rowRect.top - panelRect.top + rowRect.height / 2 - previewHeight / 2;
    const maxOffsetY = Math.max(0, panelRect.height - previewHeight);
    return Math.max(0, Math.min(offsetY, maxOffsetY));
  }, []);

  const resolveListPlacement = useCallback((): ComputedListPlacement | null => {
    const panel = panelRef.current;
    if (!panel) {
      return null;
    }

    const panelRect = panel.getBoundingClientRect();
    const hostDetail = hostAnchorDetailRef.current;
    const bounded = isBoundedOverlayMode(hostDetail);
    const dpiScaleX = resolveHostDpiScaleX(hostDetail);

    if (bounded) {
      return resolveBoundedListPlacement(hostDetail, dpiScaleX);
    }

    if (!anchorContext) {
      return null;
    }

    return computeListPlacement({
      cursorX: anchorContext.cursorX,
      cursorY: anchorContext.cursorY,
      workWidth: anchorContext.workWidth,
      workHeight: anchorContext.workHeight,
      listWidth: panelRect.width,
      listHeight: panelRect.height,
      previewWidthHint: resolvePreviewWidthPlacementHint(hostDetail, dpiScaleX)
    });
  }, [anchorContext]);

  const recomputeListPlacement = useCallback((): void => {
    const placement = resolveListPlacement();
    if (!placement) {
      applyLayoutState({ previewOffsetY: 0, placement: null, listPlacementKey: "" });
      return;
    }

    const listPlacementKey = [
      placement.left.toFixed(1),
      placement.top.toFixed(1),
      placement.previewOnLeft ? "L" : "R"
    ].join("|");

    const offsetY = computePreviewOffsetY();
    applyLayoutState({ previewOffsetY: offsetY, placement, listPlacementKey });
  }, [applyLayoutState, computePreviewOffsetY, resolveListPlacement]);

  const recomputePreviewOffsetOnly = useCallback((): void => {
    const placement = computedPlacement ?? resolveListPlacement();
    if (!placement) {
      return;
    }

    const offsetY = computePreviewOffsetY();
    const listPlacementKey = layoutSnapshotRef.current.listPlacementKey;
    applyLayoutState({ previewOffsetY: offsetY, placement, listPlacementKey });
  }, [applyLayoutState, computePreviewOffsetY, computedPlacement, resolveListPlacement]);

  const syncAnchorContext = useCallback((detail: QuickPasteStateDetail): void => {
    const root = rootRef.current;
    const overlayWidth = root?.clientWidth ?? window.innerWidth;
    const overlayHeight = root?.clientHeight ?? window.innerHeight;

    if (isDevPreviewShellEnabled()) {
      const rect = root?.getBoundingClientRect();
      const devDetail: QuickPasteStateDetail = {
        ...detail,
        anchorScreenX: Math.round((rect?.width ?? overlayWidth) * 0.32),
        anchorScreenY: Math.round((rect?.height ?? overlayHeight) * 0.28),
        workAreaLeftPx: 0,
        workAreaTopPx: 0,
        workAreaWidthPx: Math.round(rect?.width ?? overlayWidth),
        workAreaHeightPx: Math.round(rect?.height ?? overlayHeight)
      };
      setAnchorContext(resolveAnchorContext(devDetail, overlayWidth, overlayHeight));
      return;
    }

    setAnchorContext(resolveAnchorContext(detail, overlayWidth, overlayHeight));
  }, []);

  useEffect(() => {
    document.documentElement.classList.add("cliphost-quick-paste-overlay");

    const applyThemeFromConfig = (): void => {
      void clipApi.getConfig().then((config) => {
        applyUiThemeModeToDocument(config.uiThemeMode, {
          windowBackground: config.windowBackground,
          fontForeground: config.fontForeground
        });
      });
    };

    applyThemeFromConfig();

    const refreshPinOverlayStatus = (): void => {
      void clipApi.getPinOverlayStatus().then(setPinOverlayStatus).catch(() => {
        setPinOverlayStatus({ snipasteAvailable: false, pixPinAvailable: false });
      });
    };
    refreshPinOverlayStatus();

    const onThemeMode = (event: Event): void => {
      applyUiThemeModeToDocument((event as CustomEvent<string>).detail);
    };
    const onClipTheme = (event: Event): void => {
      const detail = (event as CustomEvent<{ uiThemeMode?: string; windowBackground?: string; fontForeground?: string }>)
        .detail;
      applyUiThemeModeToDocument(detail?.uiThemeMode, detail);
    };
    window.addEventListener("cea-theme-mode-change", onThemeMode as EventListener);
    window.addEventListener(CeaClipThemeChangeEvent, onClipTheme as EventListener);

    const applyState = (detail: QuickPasteStateDetail): void => {
      const revision = detail.stateRevision;
      if (typeof revision === "number" && revision > 0) {
        if (revision < stateRevisionRef.current) {
          return;
        }
        stateRevisionRef.current = revision;
      }

      const nextVisible = detail.visible === true;
      // Rust advances stateRevision on every selection; C# uses it for sessions.
      // Keep the current surface visible while updating rows and their preview.
      const sessionRevision =
        typeof detail.sessionRevision === "number" && detail.sessionRevision > 0
          ? detail.sessionRevision
          : typeof revision === "number" && revision > 0 ? revision : stateRevisionRef.current;

      console.log(
        "[QuickPasteOverlay] applyState visible=",
        nextVisible,
        "stateRevision=",
        revision,
        "sessionRevision=",
        sessionRevision,
        "wasVisible=",
        wasVisibleRef.current
      );

      hostAnchorDetailRef.current = detail;
      const wasVisible = wasVisibleRef.current;
      if (!nextVisible) {
        placementSessionRevisionRef.current = 0;
        placementReadySentRef.current = "";
        parkClusterOffScreen();
        setPlacementReady(false);
        setComputedPlacement(null);
        setAnchorContext(null);
        clearArmedAction();
        wasVisibleRef.current = false;
      } else if (!wasVisible) {
        resetPlacementForNewSession(sessionRevision);
        setAnchorContext(null);
        wasVisibleRef.current = true;
        void clipApi.getPinOverlayStatus().then(setPinOverlayStatus).catch(() => {
          /* keep previous status */
        });
      } else if (sessionRevision !== placementSessionRevisionRef.current) {
        resetPlacementForNewSession(sessionRevision);
        setAnchorContext(null);
      }

      setVisible(nextVisible);
      setActiveIndex(Math.max(0, detail.activeIndex ?? 0));
      setHoverCancel(detail.hoverCancel === true);
      setItems(Array.isArray(detail.items) ? detail.items : []);
      setRowActionsConfig(parseQuickPasteRowActionsConfig(detail));
      if (typeof detail.overlayHint === "string" && detail.overlayHint.trim()) {
        setOverlayHint(detail.overlayHint.trim());
      }
      if (detail.fifoArmed === true && typeof detail.fifoBanner === "string" && detail.fifoBanner.trim()) {
        setFifoBanner(detail.fifoBanner.trim());
      } else {
        setFifoBanner(null);
      }
      if (typeof detail.snipasteAvailable === "boolean" || typeof detail.pixPinAvailable === "boolean") {
        setPinOverlayStatus({
          snipasteAvailable: detail.snipasteAvailable === true,
          pixPinAvailable: detail.pixPinAvailable === true
        });
      }
      setArmedAction(deserializeQuickPasteArmedActionFromState(detail));
      syncAnchorContext(detail);
    };

    const deliver = (detail: QuickPasteStateDetail): void => {
      applyState(detail ?? {});
    };

    const w = window as Window & {
      __clipHostQuickPasteDeliver?: (detail: QuickPasteStateDetail) => void;
      __clipHostQuickPasteQueue?: QuickPasteStateDetail[];
    };
    w.__clipHostQuickPasteDeliver = deliver;
    const queued = w.__clipHostQuickPasteQueue;
    if (Array.isArray(queued) && queued.length > 0) {
      for (const detail of queued) {
        applyState(detail);
      }
      w.__clipHostQuickPasteQueue = [];
    }

    const onState = (event: Event) => {
      applyState((event as CustomEvent<QuickPasteStateDetail>).detail ?? {});
    };
    window.addEventListener("cea-quick-paste-state", onState as EventListener);

    if (isDevPreviewShellEnabled()) {
      applyState(buildQuickPasteDevPreviewState());
    }

    return () => {
      delete w.__clipHostQuickPasteDeliver;
      window.removeEventListener("cea-quick-paste-state", onState as EventListener);
      window.removeEventListener("cea-theme-mode-change", onThemeMode as EventListener);
      window.removeEventListener(CeaClipThemeChangeEvent, onClipTheme as EventListener);
      document.documentElement.classList.remove("cliphost-quick-paste-overlay");
    };
  }, [resetPlacementForNewSession, syncAnchorContext, clearArmedAction, parkClusterOffScreen]);

  useEffect(() => {
    if (!visible) {
      return;
    }
    syncAnchorContext(hostAnchorDetailRef.current);
  }, [visible, syncAnchorContext]);

  const totalCount = items.length;

  const moveSelection = useCallback(
    (delta: number): void => {
      if (totalCount === 0 || delta === 0) {
        return;
      }

      clearArmedAction();
      setActiveIndex((prev) => stepQuickPasteActiveIndex(prev, delta, totalCount));
    },
    [totalCount, clearArmedAction]
  );

  useEffect(() => {
    if (!visible || !isDevPreviewShellEnabled()) {
      return;
    }

    const onKeyDown = (event: KeyboardEvent): void => {
      const labels = rowActionsConfig.actionKeyLabels ?? ["1", "2"];
      const shortcutKey = labels.slice(0, 2).findIndex(
        (label) => label !== "" && label.toLowerCase() === event.key.toLowerCase()
      ) + 1;
      if (!shortcutKey) {
        return;
      }

      const item = items[activeIndex];
      if (!item?.id) {
        return;
      }

      const action = listQuickPasteRowActions(item, rowActionsConfig, { pinProvider }).find(
        (entry) => entry.shortcutKey === shortcutKey
      );
      if (!action) {
        clearArmedAction();
        return;
      }

      event.preventDefault();
      armActionFromDevKeyboard(armedActionFromRowAction(item.id, action));
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [visible, items, activeIndex, clearArmedAction, armActionFromDevKeyboard, rowActionsConfig, pinProvider]);

  useEffect(() => {
    if (!armedAction) {
      return;
    }
    const activeItemId = items[activeIndex]?.id;
    if (!activeItemId || activeItemId !== armedAction.itemId) {
      clearArmedAction();
    }
  }, [activeIndex, armedAction, items, clearArmedAction]);

  useEffect(() => {
    if (!visible || totalCount === 0) {
      return;
    }

    const root = rootRef.current;
    if (!root) {
      return;
    }

    const onWheel = (event: WheelEvent): void => {
      if (event.deltaY === 0) {
        return;
      }

      event.preventDefault();
      event.stopPropagation();
      moveSelection(event.deltaY > 0 ? 1 : -1);
    };

    root.addEventListener("wheel", onWheel, { passive: false });
    return () => root.removeEventListener("wheel", onWheel);
  }, [visible, totalCount, moveSelection]);

  const activeItem = items[activeIndex] ?? null;
  const activePreviewMode = activeItem ? resolveQuickPastePreviewMode(activeItem) : "empty";
  const activeImagePreview = activePreviewMode === "image";
  const activeColorPreview = activePreviewMode === "color";
  const visibleRows = useMemo(() => {
    const maxRows = Math.min(totalCount, 8);
    const start = Math.max(0, Math.min(activeIndex - 2, totalCount - maxRows));
    return items.slice(start, start + maxRows).map((item, offset) => {
      const index = start + offset;
      const display = getQuickPasteDisplayIndex(items, index);
      return {
        item,
        index,
        displayNumber: display.displayNumber,
        isPinnedIndex: display.isPinned
      };
    });
  }, [activeIndex, items, totalCount]);

  useLayoutEffect(() => {
    if (!visible || !activeItem) {
      layoutSnapshotRef.current = { previewOffsetY: 0, listPlacementKey: "" };
      setPreviewOffsetY(0);
      setComputedPlacement(null);
      setPlacementReady(false);
      return;
    }
    recomputeListPlacement();
  }, [visible, activeItem, anchorContext, visibleRows, recomputeListPlacement]);

  useLayoutEffect(() => {
    if (!visible || !activeItem || !computedPlacement) {
      return;
    }
    recomputePreviewOffsetOnly();
  }, [visible, activeItem, activeIndex, computedPlacement, recomputePreviewOffsetOnly]);

  useLayoutEffect(() => {
    if (!visible || !computedPlacement) {
      return;
    }

    const sessionRevision = placementSessionRevisionRef.current;
    const readyKey = `${sessionRevision}|${layoutSnapshotRef.current.listPlacementKey}`;
    if (placementReadySentRef.current === readyKey) {
      return;
    }

    let cancelled = false;
    let firstFrame = 0;
    firstFrame = requestAnimationFrame(() => {
      if (cancelled) {
        return;
      }

      requestAnimationFrame(() => {
        if (
          cancelled ||
          sessionRevision !== placementSessionRevisionRef.current ||
          placementReadySentRef.current === readyKey
        ) {
          return;
        }

        setPlacementReady(true);
        placementReadySentRef.current = readyKey;
        // Selection can advance during the two layout frames. Acknowledge the
        // current state, while the session guard above still retires stale work.
        const revision = stateRevisionRef.current;
        console.log(
          "[QuickPasteOverlay] placementReady revision=",
          revision,
          "sessionRevision=",
          sessionRevision,
          "readyKey=",
          readyKey
        );
        if (!isDevPreviewShellEnabled()) {
          const panelRect = panelRef.current?.getBoundingClientRect();
          const previewRect = previewSlotRef.current?.getBoundingClientRect();
          if (panelRect) {
            const left = Math.min(panelRect.left, previewRect?.left ?? panelRect.left);
            const top = Math.min(panelRect.top, previewRect?.top ?? panelRect.top);
            const right = Math.max(panelRect.right, previewRect?.right ?? panelRect.right);
            const bottom = Math.max(panelRect.bottom, previewRect?.bottom ?? panelRect.bottom);
            postQuickPastePlacementReady(revision, {
              left,
              top,
              width: right - left,
              height: bottom - top
            });
          } else {
            postQuickPastePlacementReady(revision);
          }
        }
      });
    });

    return () => {
      cancelled = true;
      cancelAnimationFrame(firstFrame);
    };
  }, [visible, computedPlacement]);

  useEffect(() => {
    const panel = panelRef.current;
    const previewSlot = previewSlotRef.current;
    if (!visible || !panel) {
      return;
    }

    let lastPanelWidth = 0;
    let lastPanelHeight = 0;
    let lastPreviewHeight = 0;
    let lastHitKey = "";
    const postHitBounds = (): void => {
      if (isDevPreviewShellEnabled()) {
        return;
      }

      const panelRect = panel.getBoundingClientRect();
      const previewRect = previewSlot?.getBoundingClientRect();
      const previewLive =
        previewRect && previewRect.width >= 1 && previewRect.height >= 1 ? previewRect : null;
      const left = Math.min(panelRect.left, previewLive?.left ?? panelRect.left);
      const top = Math.min(panelRect.top, previewLive?.top ?? panelRect.top);
      const right = Math.max(panelRect.right, previewLive?.right ?? panelRect.right);
      const bottom = Math.max(panelRect.bottom, previewLive?.bottom ?? panelRect.bottom);
      if (right - left < 1 || bottom - top < 1) {
        return;
      }

      const key = [Math.round(left), Math.round(top), Math.round(right), Math.round(bottom)].join(",");
      if (key === lastHitKey) {
        return;
      }

      lastHitKey = key;
      postQuickPastePlacementReady(stateRevisionRef.current, {
        left,
        top,
        width: right - left,
        height: bottom - top
      });
    };
    const observer = new ResizeObserver(() => {
      postHitBounds();
      const panelRect = panel.getBoundingClientRect();
      const previewHeight = previewSlot?.getBoundingClientRect().height ?? 0;
      const panelSizeChanged =
        Math.abs(panelRect.width - lastPanelWidth) >= 1 ||
        Math.abs(panelRect.height - lastPanelHeight) >= 1;
      const previewHeightChanged = Math.abs(previewHeight - lastPreviewHeight) >= 1;

      if (panelSizeChanged) {
        lastPanelWidth = panelRect.width;
        lastPanelHeight = panelRect.height;
        recomputeListPlacement();
        return;
      }

      if (previewHeightChanged) {
        lastPreviewHeight = previewHeight;
        recomputePreviewOffsetOnly();
      }
    });
    observer.observe(panel);
    if (previewSlot) {
      observer.observe(previewSlot);
    }
    postHitBounds();
    return () => observer.disconnect();
  }, [visible, activeItem?.id, recomputeListPlacement, recomputePreviewOffsetOnly]);

  const previewMaxWidthPx = useMemo(() => {
    if (!computedPlacement) {
      return undefined;
    }

    const safe = EDGE_SAFE_PX;
    const panelWidth = panelRef.current?.getBoundingClientRect().width ?? 380;
    const workWidth =
      anchorContext?.workWidth ??
      (typeof hostAnchorDetailRef.current.overlayWidthPx === "number"
        ? hostAnchorDetailRef.current.overlayWidthPx / resolveHostDpiScaleX(hostAnchorDetailRef.current)
        : window.innerWidth);

    if (computedPlacement.previewOnLeft) {
      return Math.max(120, computedPlacement.left - safe - CLUSTER_GAP_PX);
    }

    return Math.max(
      120,
      workWidth - safe - computedPlacement.left - panelWidth - CLUSTER_GAP_PX
    );
  }, [anchorContext, computedPlacement, visibleRows]);

  const imagePreviewMaxHeightPx = useMemo(() => {
    if (!activeImagePreview || !computedPlacement) {
      return undefined;
    }

    const safe = EDGE_SAFE_PX;
    const available = anchorContext
      ? anchorContext.workHeight - safe * 2 - computedPlacement.top - 40
      : window.innerHeight - safe * 2 - computedPlacement.top - 40;
    return Math.max(72, Math.min(520, window.innerHeight * 0.7, available));
  }, [activeImagePreview, anchorContext, computedPlacement]);

  useEffect(() => {
    if (!visible || !computedPlacement) {
      return;
    }

    const shown = placementReady || isBoundedOverlayMode(hostAnchorDetailRef.current);
    console.log(
      "[QuickPasteOverlay] clusterStyle",
      "placementReady=",
      placementReady,
      "bounded=",
      isBoundedOverlayMode(hostAnchorDetailRef.current),
      "left=",
      computedPlacement.left,
      "top=",
      computedPlacement.top,
      "visibility=",
      shown ? "visible" : "hidden"
    );
  }, [visible, computedPlacement, placementReady]);

  if (!visible) {
    return null;
  }

  const previewOnLeft = computedPlacement?.previewOnLeft ?? false;
  const boundedOverlay = isBoundedOverlayMode(hostAnchorDetailRef.current);
  const clusterClass = [
    "quick-paste-overlay-cluster",
    previewOnLeft ? "quick-paste-overlay-cluster--preview-left" : "",
    !placementReady && !boundedOverlay ? "quick-paste-overlay-cluster--placement-pending" : ""
  ]
    .filter(Boolean)
    .join(" ");

  const clusterInlineStyle =
    computedPlacement && (placementReady || boundedOverlay)
      ? {
          left: `${computedPlacement.left}px`,
          top: `${computedPlacement.top}px`,
          visibility: "visible" as const
        }
      : {
          left: `${OFF_SCREEN_PX}px`,
          top: `${OFF_SCREEN_PX}px`,
          visibility: "hidden" as const
        };

  const previewSlotClass = [
    "quick-paste-overlay-preview-slot",
    activeImagePreview
      ? "quick-paste-overlay-preview-slot--image"
      : activeColorPreview
        ? "quick-paste-overlay-preview-slot--color"
        : "quick-paste-overlay-preview-slot--adaptive"
  ].join(" ");

  const previewSlotStyle: CSSProperties = {
    marginTop: `${previewOffsetY}px`,
    width: activeImagePreview ? "max-content" : undefined,
    ...(previewMaxWidthPx !== undefined ? { maxWidth: `${previewMaxWidthPx}px` } : {})
  };

  return (
    <div
      ref={rootRef}
      className={`quick-paste-overlay-root${hoverCancel ? " quick-paste-overlay-root--cancel" : ""}`}
    >
      <div ref={clusterRef} className={clusterClass} style={clusterInlineStyle}>
        <div ref={panelRef} className="quick-paste-overlay-panel">
          {fifoBanner ? <div className="quick-paste-overlay-fifo-banner">{fifoBanner}</div> : null}
          {totalCount === 0 ? (
            <div className="quick-paste-overlay-empty">暂无记录</div>
          ) : (
            <ul className="quick-paste-overlay-list">
              {visibleRows.map(({ item, index, displayNumber, isPinnedIndex }) => (
                <QuickPasteItemRow
                  key={item.id || String(index)}
                  item={item}
                  displayNumber={displayNumber}
                  isPinnedIndex={isPinnedIndex}
                  active={index === activeIndex}
                />
              ))}
            </ul>
          )}
          <div className="quick-paste-overlay-hint">{overlayHint}</div>
        </div>
        {activeItem ? (
          <div ref={previewSlotRef} className={previewSlotClass} style={previewSlotStyle}>
            <QuickPasteDetailPreview
              item={activeItem}
              armedAction={armedAction}
              rowActionsConfig={rowActionsConfig}
              pinProvider={pinProvider}
              maxHeightPx={activeImagePreview ? imagePreviewMaxHeightPx : undefined}
            />
          </div>
        ) : null}
      </div>
    </div>
  );
}
