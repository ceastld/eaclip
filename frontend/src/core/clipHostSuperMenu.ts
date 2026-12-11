import { postHostWebViewMessage } from "./hostWebViewMessage";

import type {
  SuperMenuHostStyle,
  SuperMenuNodePage,
  SuperMenuSessionSnapshot
} from "../ui/superMenuTypes";

export const CeaSuperMenuStateEvent = "cea-super-menu-state";

export type ClipHostSuperMenuStateDetail = {
  visible?: boolean;
  generation?: number;
  sessionId?: string;
  /** Verb action from host (window / file / favor / …). May arrive as enum index. */
  action?: string | number;
  style?: SuperMenuHostStyle;
  root?: SuperMenuNodePage;
  message?: string;
  anchorScreenX?: number;
  anchorScreenY?: number;
  workAreaLeftPx?: number;
  workAreaTopPx?: number;
  workAreaWidthPx?: number;
  workAreaHeightPx?: number;
  overlayLeftPx?: number;
  overlayTopPx?: number;
  overlayWidthPx?: number;
  overlayHeightPx?: number;
  hostDpiScaleX?: number;
  hostDpiScaleY?: number;
};

type SuperMenuWindow = Window & {
  __clipHostSuperMenuDeliver?: (raw: unknown) => void;
  __clipHostSuperMenuQueue?: unknown[];
};

function asObject(raw: unknown): Record<string, unknown> | null {
  if (!raw || typeof raw !== "object") {
    return null;
  }
  return raw as Record<string, unknown>;
}

export function normalizeSuperMenuState(raw: unknown): ClipHostSuperMenuStateDetail | null {
  const d = asObject(raw);
  if (!d) {
    return null;
  }

  const styleObj = asObject(d.style);
  const rootObj = asObject(d.root);
  const itemsRaw = rootObj && Array.isArray(rootObj.items) ? rootObj.items : [];

  const style: SuperMenuHostStyle | undefined = styleObj
    ? {
        menuFontSize: Number(styleObj.menuFontSize ?? 13) || 13,
        iconSize: Number(styleObj.iconSize ?? 16) || 16,
        menuMaxWidth: Number(styleObj.menuMaxWidth ?? 280) || 280,
        showMenuLocation:
          typeof styleObj.showMenuLocation === "number" ? styleObj.showMenuLocation : undefined
      }
    : undefined;

  const root: SuperMenuNodePage | undefined = rootObj
    ? {
        items: itemsRaw as SuperMenuNodePage["items"],
        status: (String(rootObj.status ?? "Ready") as SuperMenuNodePage["status"]) || "Ready",
        message: typeof rootObj.message === "string" ? rootObj.message : undefined,
        hasMore: Boolean(rootObj.hasMore),
        nextCursor: typeof rootObj.nextCursor === "string" ? rootObj.nextCursor : undefined
      }
    : undefined;

  return {
    visible: Boolean(d.visible),
    generation: typeof d.generation === "number" ? d.generation : undefined,
    sessionId: typeof d.sessionId === "string" ? d.sessionId : undefined,
    // Host may push string verb names or numeric MenuVerbAction values.
    action:
      typeof d.action === "string"
        ? d.action
        : typeof d.action === "number"
          ? String(d.action)
          : undefined,
    style,
    root,
    message: typeof d.message === "string" ? d.message : undefined,
    anchorScreenX: typeof d.anchorScreenX === "number" ? d.anchorScreenX : undefined,
    anchorScreenY: typeof d.anchorScreenY === "number" ? d.anchorScreenY : undefined,
    workAreaLeftPx: typeof d.workAreaLeftPx === "number" ? d.workAreaLeftPx : undefined,
    workAreaTopPx: typeof d.workAreaTopPx === "number" ? d.workAreaTopPx : undefined,
    workAreaWidthPx: typeof d.workAreaWidthPx === "number" ? d.workAreaWidthPx : undefined,
    workAreaHeightPx: typeof d.workAreaHeightPx === "number" ? d.workAreaHeightPx : undefined,
    overlayLeftPx: typeof d.overlayLeftPx === "number" ? d.overlayLeftPx : undefined,
    overlayTopPx: typeof d.overlayTopPx === "number" ? d.overlayTopPx : undefined,
    overlayWidthPx: typeof d.overlayWidthPx === "number" ? d.overlayWidthPx : undefined,
    overlayHeightPx: typeof d.overlayHeightPx === "number" ? d.overlayHeightPx : undefined,
    hostDpiScaleX: typeof d.hostDpiScaleX === "number" ? d.hostDpiScaleX : undefined,
    hostDpiScaleY: typeof d.hostDpiScaleY === "number" ? d.hostDpiScaleY : undefined
  };
}

export function resolveMenuAnchorFromHost(
  detail: ClipHostSuperMenuStateDetail
): { x: number; y: number } | null {
  const ax = detail.anchorScreenX;
  const ay = detail.anchorScreenY;
  if (ax == null || ay == null) {
    return null;
  }
  const ox = detail.overlayLeftPx ?? 0;
  const oy = detail.overlayTopPx ?? 0;
  const sx = detail.hostDpiScaleX ?? 1;
  const sy = detail.hostDpiScaleY ?? 1;
  // Overlay-local CSS px (relative to the overlay HWND / page).
  return {
    x: (ax - ox) / sx,
    y: (ay - oy) / sy
  };
}

/** Convert overlay-local coords to viewport client coords for `position: fixed` menus. */
export function overlayLocalToClient(local: { x: number; y: number }): { x: number; y: number } {
  const page = document.querySelector(".super-menu-overlay-page");
  if (!(page instanceof HTMLElement)) {
    return local;
  }
  const rect = page.getBoundingClientRect();
  return {
    x: rect.left + local.x,
    y: rect.top + local.y
  };
}

/** Overlay page (or window) size used for percentage menu anchors. */
export function resolveOverlayViewportSize(): { width: number; height: number; left: number; top: number } {
  const page = document.querySelector(".super-menu-overlay-page");
  if (page instanceof HTMLElement) {
    const rect = page.getBoundingClientRect();
    if (rect.width > 1 && rect.height > 1) {
      return { width: rect.width, height: rect.height, left: rect.left, top: rect.top };
    }
  }
  return { width: window.innerWidth, height: window.innerHeight, left: 0, top: 0 };
}

export type MenuAnchorPct = { xPct: number; yPct: number };

/** Persist a client-point as fractions of the overlay/viewport work area. */
export function clientPointToAnchorPct(clientX: number, clientY: number): MenuAnchorPct {
  const vp = resolveOverlayViewportSize();
  const localX = clientX - vp.left;
  const localY = clientY - vp.top;
  return {
    xPct: vp.width > 0 ? localX / vp.width : 0.5,
    yPct: vp.height > 0 ? localY / vp.height : 0.55
  };
}

/** Restore a percentage anchor to viewport client coords (for position:fixed). */
export function anchorPctToClientPoint(pct: MenuAnchorPct): { x: number; y: number } {
  const vp = resolveOverlayViewportSize();
  return {
    x: Math.round(vp.left + pct.xPct * vp.width),
    y: Math.round(vp.top + pct.yPct * vp.height)
  };
}

export function toSessionSnapshot(detail: ClipHostSuperMenuStateDetail): SuperMenuSessionSnapshot | null {
  if (!detail.sessionId || !detail.root || !detail.style) {
    return null;
  }

  return {
    sessionId: detail.sessionId,
    action: detail.action,
    style: detail.style,
    root: detail.root,
    message: detail.message
  };
}

export function subscribeClipHostSuperMenuState(
  listener: (detail: ClipHostSuperMenuStateDetail) => void
): () => void {
  const win = window as SuperMenuWindow;

  const deliver = (raw: unknown): void => {
    const detail = normalizeSuperMenuState(raw);
    if (detail) {
      listener(detail);
    }
  };

  win.__clipHostSuperMenuDeliver = deliver;
  const queue = win.__clipHostSuperMenuQueue;
  if (Array.isArray(queue) && queue.length > 0) {
    const pending = queue.splice(0, queue.length);
    for (const item of pending) {
      deliver(item);
    }
  }

  const handler = (ev: Event): void => {
    deliver((ev as CustomEvent).detail);
  };
  window.addEventListener(CeaSuperMenuStateEvent, handler);
  return () => {
    window.removeEventListener(CeaSuperMenuStateEvent, handler);
    if (win.__clipHostSuperMenuDeliver === deliver) {
      delete win.__clipHostSuperMenuDeliver;
    }
  };
}

export function postSuperMenuOverlayIdle(): void {
  void postHostWebViewMessage({ v: 1, kind: "clipSuperMenu", action: "idle" });
}

/** Tell the host this pointer is on menu chrome so outside-dismiss must not fire. */
export function postSuperMenuContentPointer(): void {
  void postHostWebViewMessage({ v: 1, kind: "clipSuperMenu", action: "contentPointer" });
}
