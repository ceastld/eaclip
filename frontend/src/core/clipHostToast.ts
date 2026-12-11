import { postHostWebViewMessage } from "./hostWebViewMessage";

import type { ToastKind, ToastPlacement } from "../ui/ToastHost";
import type { ClipItemDto, ImRichSegmentDto } from "./apiClient";

/** Host → WebView: dispatched via ExecuteScript from ClipHostWebWindowBridge.PushToast. */
export const CeaClipHostToastEvent = "cea-cliphost-toast";

export type ClipHostToastDetail = {
  message?: string;
  kind?: ToastKind;
  title?: string;
  durationMs?: number;
  placement?: ToastPlacement;
  clipItem?: ClipItemDto;
};

function normalizeToastPlacement(raw: unknown): ToastPlacement | undefined {
  const s = String(raw ?? "").trim().toLowerCase();
  if (s === "bottom-center" || s === "bottomcenter" || s === "bottom_center") {
    return "bottom-center";
  }
  if (s === "bottom-right" || s === "bottomright" || s === "bottom_right") {
    return "bottom-right";
  }
  if (s === "top-right" || s === "topright" || s === "top_right") {
    return "top-right";
  }
  return undefined;
}

function normalizeImRichSegment(raw: unknown): ImRichSegmentDto | null {
  if (!raw || typeof raw !== "object") {
    return null;
  }

  const d = raw as Record<string, unknown>;
  const kind = String(d.kind ?? "text").trim().toLowerCase();
  if (kind !== "text" && kind !== "image" && kind !== "file" && kind !== "placeholder") {
    return null;
  }

  return {
    kind,
    text: typeof d.text === "string" ? d.text : null,
    path: typeof d.path === "string" ? d.path : null
  };
}

function normalizeImRichSegments(raw: unknown): ImRichSegmentDto[] | undefined {
  if (!Array.isArray(raw)) {
    return undefined;
  }

  const segments = raw
    .map((segment) => normalizeImRichSegment(segment))
    .filter((segment): segment is ImRichSegmentDto => segment != null);
  return segments.length > 0 ? segments : undefined;
}

function normalizeClipItemDto(raw: unknown): ClipItemDto | undefined {
  if (!raw || typeof raw !== "object") {
    return undefined;
  }
  const d = raw as Record<string, unknown>;
  const id = String(d.id ?? "").trim();
  if (!id) {
    return undefined;
  }
  const imRichSegments = normalizeImRichSegments(d.imRichSegments);
  return {
    id,
    title: String(d.title ?? ""),
    summary: String(d.summary ?? ""),
    displayText: String(d.displayText ?? ""),
    highlightedText: String(d.highlightedText ?? ""),
    fileCount: typeof d.fileCount === "number" ? d.fileCount : 0,
    filePaths: Array.isArray(d.filePaths) ? d.filePaths.map((p) => String(p)) : [],
    isTop: Boolean(d.isTop),
    kind: String(d.kind ?? ""),
    sourceProcessName: String(d.sourceProcessName ?? ""),
    createTime: String(d.createTime ?? ""),
    hasDetails: Boolean(d.hasDetails),
    imageSizeBytes:
      typeof d.imageSizeBytes === "number" && Number.isFinite(d.imageSizeBytes)
        ? d.imageSizeBytes
        : null,
    textLength:
      typeof d.textLength === "number" && Number.isFinite(d.textLength) ? d.textLength : null,
    imRichOrigin: typeof d.imRichOrigin === "string" ? d.imRichOrigin : null,
    ...(imRichSegments ? { imRichSegments } : {})
  };
}

function normalizeClipHostToastDetail(raw: unknown): ClipHostToastDetail | null {
  if (!raw || typeof raw !== "object") {
    return null;
  }
  const d = raw as Record<string, unknown>;
  const message = typeof d.message === "string" ? d.message.trim() : "";
  const clipItem = normalizeClipItemDto(d.clipItem);
  if (!message && !clipItem) {
    return null;
  }
  const kindRaw = String(d.kind ?? "info").trim().toLowerCase();
  const kind: ToastKind =
    kindRaw === "success" || kindRaw === "error" || kindRaw === "warning" || kindRaw === "info"
      ? kindRaw
      : "info";
  const title = typeof d.title === "string" ? d.title.trim() : "";
  const durationMs =
    typeof d.durationMs === "number" && Number.isFinite(d.durationMs)
      ? Math.max(1200, Math.min(15000, Math.round(d.durationMs)))
      : undefined;
  const placement = normalizeToastPlacement(d.placement);
  return {
    ...(message ? { message } : {}),
    kind,
    ...(title ? { title } : {}),
    ...(durationMs !== undefined ? { durationMs } : {}),
    ...(placement ? { placement } : {}),
    ...(clipItem ? { clipItem } : {})
  };
}

type ClipHostToastWindow = Window & {
  __clipHostToastQueue?: unknown[];
  __clipHostToastDeliver?: (raw: unknown) => void;
};

function deliverClipHostToastRaw(raw: unknown, listener: (detail: ClipHostToastDetail) => void): void {
  const detail = normalizeClipHostToastDetail(raw);
  if (!detail) {
    return;
  }
  listener(detail);
}

function flushQueuedClipHostToasts(listener: (detail: ClipHostToastDetail) => void): void {
  const win = window as ClipHostToastWindow;
  const queue = win.__clipHostToastQueue;
  if (!Array.isArray(queue) || queue.length === 0) {
    return;
  }

  win.__clipHostToastQueue = [];
  for (const raw of queue) {
    deliverClipHostToastRaw(raw, listener);
  }
}

export type ClipToastOverlayIdlePayload = {
  v: 1;
  kind: "clipToast";
  action: "idle";
};

export type ClipToastOverlayHoverPayload = {
  v: 1;
  kind: "clipToast";
  action: "hover" | "unhover";
};

export type ClipToastOverlayOpenEditPayload = {
  v: 1;
  kind: "clipToast";
  action: "openEdit";
  itemId: string;
};

export type ClipToastOverlaySimulatePayload = {
  v: 1;
  kind: "clipToast";
  action: "simulateText";
  itemId: string;
};

export type ClipToastOverlayPasteEnterPayload = {
  v: 1;
  kind: "clipToast";
  action: "pasteEnter";
  itemId: string;
};

export type ClipToastOverlayDismissPayload = {
  v: 1;
  kind: "clipToast";
  action: "dismiss";
};

export type ClipToastOverlayContentBoundsPayload = {
  v: 1;
  kind: "clipToast";
  action: "contentBounds";
  left: number;
  top: number;
  width: number;
  height: number;
  viewportWidth: number;
  viewportHeight: number;
  devicePixelRatio: number;
};

export type ToastOverlayContentBounds = {
  left: number;
  top: number;
  width: number;
  height: number;
};

function postCopyToastOverlayMessage(
  payload:
    | ClipToastOverlayIdlePayload
    | ClipToastOverlayHoverPayload
    | ClipToastOverlayOpenEditPayload
    | ClipToastOverlaySimulatePayload
    | ClipToastOverlayPasteEnterPayload
    | ClipToastOverlayDismissPayload
    | ClipToastOverlayContentBoundsPayload
): void {
  void postHostWebViewMessage(payload);
}

/** Signals the copy-toast overlay has no active bottom-center toasts; host may hide HWND immediately. */
export function postCopyToastOverlayIdle(): void {
  postCopyToastOverlayMessage({
    v: 1,
    kind: "clipToast",
    action: "idle"
  });
}

/** Pause/resume host idle-collapse fallback while the pointer is over the toast strip. */
export function postCopyToastOverlayHover(hovered: boolean): void {
  postCopyToastOverlayMessage({
    v: 1,
    kind: "clipToast",
    action: hovered ? "hover" : "unhover"
  });
}

/** Open the dedicated non-ephemeral clip quick-edit surface for this item. */
export function postCopyToastOverlayOpenEdit(itemId: string): void {
  const id = itemId.trim();
  if (!id) {
    return;
  }

  postCopyToastOverlayMessage({
    v: 1,
    kind: "clipToast",
    action: "openEdit",
    itemId: id
  });
}

/** Type clip item text into the last foreground window (host-side InputSimulator). */
export function postCopyToastOverlaySimulateText(itemId: string): void {
  const id = itemId.trim();
  if (!id) {
    return;
  }

  postCopyToastOverlayMessage({
    v: 1,
    kind: "clipToast",
    action: "simulateText",
    itemId: id
  });
}

/** Paste into the last foreground window, then send Enter. */
export function postCopyToastOverlayPasteEnter(itemId: string): void {
  const id = itemId.trim();
  if (!id) {
    return;
  }

  postCopyToastOverlayMessage({
    v: 1,
    kind: "clipToast",
    action: "pasteEnter",
    itemId: id
  });
}

/** Explicit dismiss (Esc / outside); host collapses the overlay HWND. */
export function postCopyToastOverlayDismiss(): void {
  postCopyToastOverlayMessage({
    v: 1,
    kind: "clipToast",
    action: "dismiss"
  });
}

/**
 * Reports the opaque toast chrome rect (CSS px relative to the WebView viewport)
 * so the host can shrink the HWND and leave transparent desktop clickable.
 */
export function postCopyToastOverlayContentBounds(bounds: ToastOverlayContentBounds): void {
  if (
    !Number.isFinite(bounds.left) ||
    !Number.isFinite(bounds.top) ||
    !Number.isFinite(bounds.width) ||
    !Number.isFinite(bounds.height) ||
    bounds.width < 1 ||
    bounds.height < 1
  ) {
    return;
  }

  postCopyToastOverlayMessage({
    v: 1,
    kind: "clipToast",
    action: "contentBounds",
    left: bounds.left,
    top: bounds.top,
    width: bounds.width,
    height: bounds.height,
    viewportWidth: window.innerWidth,
    viewportHeight: window.innerHeight,
    devicePixelRatio: window.devicePixelRatio || 1
  });
}

export function isCopyToastOverlayRoute(): boolean {
  return document.documentElement.classList.contains("cliphost-copy-toast-overlay");
}

export function subscribeClipHostToast(listener: (detail: ClipHostToastDetail) => void): () => void {
  const win = window as ClipHostToastWindow;

  const deliver = (raw: unknown): void => {
    deliverClipHostToastRaw(raw, listener);
  };

  win.__clipHostToastDeliver = deliver;
  flushQueuedClipHostToasts(listener);

  const handler = (ev: Event): void => {
    deliverClipHostToastRaw((ev as CustomEvent).detail, listener);
  };
  window.addEventListener(CeaClipHostToastEvent, handler as EventListener);

  return () => {
    window.removeEventListener(CeaClipHostToastEvent, handler as EventListener);
    if (win.__clipHostToastDeliver === deliver) {
      delete win.__clipHostToastDeliver;
    }
  };
}
