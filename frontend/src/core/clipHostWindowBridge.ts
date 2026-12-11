import {
  CLIP_HOST_WINDOW_STATE_EVENT,
  type ClipHostWindowStateDetail
} from "./clipHostTitleBarTypes";
import { postHostWebViewMessage } from "./hostWebViewMessage";
import { isTauriClipHost } from "./clipHostEnvironment";

export type ClipHostWindowAction =
  | "beginWindowMove"
  | "hide"
  | "setPinned"
  | "setCollapsed"
  | "setSpaModalOpen"
  | "setMonitorPaused";

export type ClipHostWindowPayload = {
  v: 1;
  kind: "clipHostWindow";
  action: ClipHostWindowAction;
  value?: boolean;
  host?: ClipHostWindowStateDetail["host"];
};

function postWebViewMessage(payload: unknown, httpFallbackPath?: string): void {
  void postHostWebViewMessage(payload, httpFallbackPath).then((result) => {
    if (!result || typeof result !== "object") {
      return;
    }
    const kind = (payload as { kind?: unknown }).kind;
    if (kind === "clipHostWindow") {
      applyClipHostWindowStatePatch(result as Partial<ClipHostWindowStateDetail>);
    }
  });
}

type ClipHostWindowSyncHost = {
  beginCaptionDrag?: () => void;
};

export type ClipHostWindowDragAnchor = {
  clientX: number;
  clientY: number;
  devicePixelRatio: number;
};

export const CLIP_HOST_NATIVE_DRAG_REGIONS_CLASS = "clip-host-native-drag-regions";

/**
 * Titlebar slots that app.css turns into native WebView2 caption regions. Keep in
 * sync with the `.clip-host-native-drag-regions` rules there. Presses inside them
 * never reach the page; every other non-control titlebar press uses the IPC drag.
 */
export const CLIP_HOST_NATIVE_DRAG_SLOT_SELECTOR = [
  ".clip-host-titlebar-title",
  ".clip-host-titlebar-context-label",
  ".clip-host-titlebar-drag",
  ".clip-host-titlebar-center:not(:has(.clip-host-titlebar-search-input))"
].join(",");

type TauriWindowInvoke = (cmd: string, args?: ClipHostWindowDragAnchor) => unknown;

function getTauriWindowInvoke(): TauriWindowInvoke | undefined {
  return (
    window as unknown as { __TAURI_INTERNALS__?: { invoke?: TauriWindowInvoke } }
  ).__TAURI_INTERNALS__?.invoke;
}

let nativeTitlebarDragSupportRequest: Promise<boolean> | undefined;

/** Read the actual WebView capability once; a failed query keeps the IPC fallback. */
export function queryClipHostNativeTitlebarDragSupport(): Promise<boolean> {
  if (!isTauriClipHost()) {
    return Promise.resolve(false);
  }
  if (!nativeTitlebarDragSupportRequest) {
    nativeTitlebarDragSupportRequest = (async () => {
      const invoke = getTauriWindowInvoke();
      if (typeof invoke !== "function") {
        return false;
      }
      try {
        return (await invoke("get_native_titlebar_drag_support")) === true;
      } catch (error) {
        console.warn("ClipHost native titlebar drag support query failed", error);
        return false;
      }
    })();
  }
  return nativeTitlebarDragSupportRequest;
}

/** CSS and the input bridge switch together so native caption input starts once. */
export function isClipHostNativeTitlebarDragEnabled(): boolean {
  return isTauriClipHost() && document.documentElement.classList.contains(CLIP_HOST_NATIVE_DRAG_REGIONS_CLASS);
}

function getClipHostWindowSyncHost(): ClipHostWindowSyncHost | undefined {
  const hostObjects = (window as unknown as {
    chrome?: { webview?: { hostObjects?: { sync?: { clipHostWindow?: ClipHostWindowSyncHost } } } };
  }).chrome?.webview?.hostObjects?.sync;
  return hostObjects?.clipHostWindow;
}

function beginTauriWindowDrag(anchor: ClipHostWindowDragAnchor): void {
  const invoke = getTauriWindowInvoke();
  if (typeof invoke !== "function") {
    console.warn("ClipHost native window drag is unavailable");
    return;
  }
  try {
    void Promise.resolve(invoke("begin_host_window_drag", { ...anchor })).catch((error) => {
      console.warn("ClipHost native window drag failed", error);
    });
  } catch (error) {
    console.warn("ClipHost native window drag failed", error);
  }
}

/**
 * True when the press is owned by a native caption region. Without a concrete
 * element outside those slots, assume native ownership so a drag never starts twice.
 */
function isOwnedByNativeDragRegion(origin: EventTarget | null | undefined): boolean {
  if (!isClipHostNativeTitlebarDragEnabled()) {
    return false;
  }
  if (typeof Element === "undefined" || !(origin instanceof Element)) {
    return true;
  }
  return origin.closest(CLIP_HOST_NATIVE_DRAG_SLOT_SELECTOR) !== null;
}

/**
 * Starts native caption drag with the pointerdown position, before async IPC can
 * lose the grab anchor. C# keeps its synchronous host object and notification.
 * `origin` is the pressed element: titlebar gaps outside native slots still drag.
 */
export function beginClipHostWindowDragMove(
  anchor?: ClipHostWindowDragAnchor,
  origin?: EventTarget | null
): void {
  if (isTauriClipHost()) {
    // Tauri owns native IPC; do not look up a C# COM host object in its WebView.
    if (isOwnedByNativeDragRegion(origin)) {
      return;
    }
    if (!anchor) {
      console.warn("ClipHost native window drag requires a pointerdown position");
      return;
    }
    beginTauriWindowDrag(anchor);
    return;
  }
  const host = getClipHostWindowSyncHost();
  if (host?.beginCaptionDrag) {
    try {
      host.beginCaptionDrag();
      postClipHostWindowAction("beginWindowMove", true);
      return;
    } catch {
      // Fall through.
    }
  }
  postClipHostWindowAction("beginWindowMove", false);
}

export function postClipHostWindowAction(action: ClipHostWindowAction, value?: boolean): void {
  if (action === "beginWindowMove" && isClipHostNativeTitlebarDragEnabled()) {
    return;
  }
  if (action === "setPinned" || action === "setCollapsed" || action === "setMonitorPaused") {
    const key =
      action === "setPinned" ? "isPinned" : action === "setCollapsed" ? "isCollapsed" : "isMonitorPaused";
    applyClipHostWindowStatePatch({ [key]: value === true });
  }
  const payload: ClipHostWindowPayload = {
    v: 1,
    kind: "clipHostWindow",
    action,
    host: getClipHostWindowState()?.host ?? "clipboard",
    ...(value === undefined ? {} : { value })
  };
  postWebViewMessage(payload, "/api/clip/host-window");
}

export type ClipQuickPastePlacementReadyPayload = {
  v: 1;
  kind: "clipQuickPaste";
  action: "placementReady";
  stateRevision: number;
  clusterLeft?: number;
  clusterTop?: number;
  clusterWidth?: number;
  clusterHeight?: number;
  viewportWidth: number;
  viewportHeight: number;
  devicePixelRatio: number;
};

export type QuickPasteClusterBounds = {
  left: number;
  top: number;
  width: number;
  height: number;
};

/** Signals quick-paste overlay layout is measured; host may raise window opacity. */
export function postQuickPastePlacementReady(
  stateRevision: number,
  clusterBounds?: QuickPasteClusterBounds
): void {
  const payload: ClipQuickPastePlacementReadyPayload = {
    v: 1,
    kind: "clipQuickPaste",
    action: "placementReady",
    stateRevision,
    viewportWidth: window.innerWidth,
    viewportHeight: window.innerHeight,
    devicePixelRatio: window.devicePixelRatio || 1,
    ...(clusterBounds
      ? {
          clusterLeft: clusterBounds.left,
          clusterTop: clusterBounds.top,
          clusterWidth: clusterBounds.width,
          clusterHeight: clusterBounds.height
        }
      : {})
  };
  postWebViewMessage(payload);
}

export type ClipQuickPasteSimulatePayload = {
  v: 1;
  kind: "clipQuickPaste";
  action: "simulateText";
  itemId: string;
};

/** Type clip item text into the captured quick-paste target (host-side InputSimulator). */
export function postQuickPasteSimulateText(itemId: string): void {
  const payload: ClipQuickPasteSimulatePayload = {
    v: 1,
    kind: "clipQuickPaste",
    action: "simulateText",
    itemId
  };
  postWebViewMessage(payload);
}

export type ClipQuickPasteArmedPayload = {
  v: 1;
  kind: "clipQuickPaste";
  action: "armedAction";
  itemId: string | null;
  armedKind: "pin" | "simulate" | "open" | null;
  pinProvider?: "snipaste" | "pixpin";
  openTargetKind?: "uri" | "path";
  openTargetValue?: string;
};

/** Reports keyboard-armed quick-paste action (legacy bridge; host hook is authoritative). */
export function postQuickPasteArmedAction(payload: {
  itemId: string | null;
  armedKind: "pin" | "simulate" | "open" | null;
  pinProvider?: "snipaste" | "pixpin";
  openTargetKind?: "uri" | "path";
  openTargetValue?: string;
}): void {
  const message: ClipQuickPasteArmedPayload = {
    v: 1,
    kind: "clipQuickPaste",
    action: "armedAction",
    itemId: payload.itemId,
    armedKind: payload.armedKind,
    ...(payload.pinProvider ? { pinProvider: payload.pinProvider } : {}),
    ...(payload.openTargetKind ? { openTargetKind: payload.openTargetKind } : {}),
    ...(payload.openTargetValue ? { openTargetValue: payload.openTargetValue } : {})
  };
  postWebViewMessage(message);
}

type ClipHostWindowStateWindow = Window & {
  __clipHostWindowState?: ClipHostWindowStateDetail;
};

export function getClipHostWindowState(): ClipHostWindowStateDetail | null {
  const cached = (window as ClipHostWindowStateWindow).__clipHostWindowState;
  return cached && typeof cached === "object" ? cached : null;
}

/** Merge host window chrome state and notify the title bar (HTTP path has no eval inject). */
export function applyClipHostWindowStatePatch(patch: Partial<ClipHostWindowStateDetail>): void {
  if (!patch || typeof patch !== "object") {
    return;
  }
  const prev = getClipHostWindowState();
  const host = patch.host ?? prev?.host ?? "clipboard";
  const detail: ClipHostWindowStateDetail = {
    ...(prev ?? { host }),
    ...patch,
    host
  };
  (window as ClipHostWindowStateWindow).__clipHostWindowState = detail;
  window.dispatchEvent(new CustomEvent(CLIP_HOST_WINDOW_STATE_EVENT, { detail }));
}

/** True when the SPA runs in the clipboard host WebView (or dev mock without host state). */
export function isClipboardHostWindow(): boolean {
  const host = getClipHostWindowState()?.host;
  return host === "clipboard" || host === undefined;
}

export function isMainHostWindow(): boolean {
  return getClipHostWindowState()?.host === "main";
}

export function subscribeClipHostWindowState(
  listener: (detail: ClipHostWindowStateDetail) => void
): () => void {
  const handler = (ev: Event): void => {
    const detail = (ev as CustomEvent<ClipHostWindowStateDetail>).detail;
    if (!detail || typeof detail !== "object") {
      return;
    }
    listener(detail);
  };
  window.addEventListener(CLIP_HOST_WINDOW_STATE_EVENT, handler as EventListener);

  const cached = (window as ClipHostWindowStateWindow).__clipHostWindowState;
  if (cached && typeof cached === "object") {
    listener(cached);
  }

  return () => window.removeEventListener(CLIP_HOST_WINDOW_STATE_EVENT, handler as EventListener);
}
