import { isTauriClipHost } from "./clipHostEnvironment";
import type { ClipContextMenuEntry, ClipContextMenuState } from "../ui/clipContextMenu";

export type NativeContextMenuEntry =
  | Omit<Extract<ClipContextMenuEntry, { kind: "action" }>, "onClick">
  | Exclude<ClipContextMenuEntry, { kind: "action" }>;

export type NativeContextMenuOpen = {
  sessionId: string;
  documentId: string;
  point: [number, number];
  entries: NativeContextMenuEntry[];
  theme: "dark" | "light";
  ariaLabel: string;
};

export type NativeContextMenuState = NativeContextMenuOpen & {
  workAreaWidthCss: number;
  workAreaHeightCss: number;
};

export type NativeContextMenuResult = {
  sessionId: string;
  documentId: string;
  type: "select" | "dismiss" | "fallback";
  key?: string;
};

export type NativeContextMenuPopup = {
  open: (payload: NativeContextMenuOpen) => Promise<unknown>;
  close: (sessionId: string) => Promise<unknown>;
  choose: (sessionId: string, key: string) => Promise<unknown>;
  fit: (sessionId: string, width: number, height: number) => Promise<unknown>;
  ready: () => Promise<unknown>;
};

type PopupWindow = Window & {
  __clipHostContextMenuPopup?: NativeContextMenuPopup;
  __clipHostContextMenuDeliver?: (detail: NativeContextMenuResult) => void;
  __clipHostContextMenuState?: (detail: NativeContextMenuState | null) => void;
  __clipHostContextMenuPending?: NativeContextMenuState | null;
};

export function getNativeContextMenuPopup(): NativeContextMenuPopup | undefined {
  if (!isTauriClipHost()) return undefined;
  const api = (window as PopupWindow).__clipHostContextMenuPopup;
  return api && [api.open, api.close, api.choose, api.fit, api.ready].every((method) => typeof method === "function")
    ? api : undefined;
}

let sequence = 0;
let documentId: string | undefined;
function nextToken(): string {
  return typeof crypto !== "undefined" && typeof crypto.randomUUID === "function"
    ? crypto.randomUUID() : `context-menu-${Date.now()}-${++sequence}-${Math.random().toString(36).slice(2)}`;
}

export function serializeNativeContextMenuEntries(entries: ClipContextMenuEntry[]): NativeContextMenuEntry[] {
  return entries.map((entry) => {
    if (entry.kind !== "action") return { ...entry };
    const { kind, key, label, danger, layout, icon, tileLabel } = entry;
    return {
      kind, key, label,
      ...(danger === undefined ? {} : { danger }),
      ...(layout === undefined ? {} : { layout }),
      ...(icon === undefined ? {} : { icon: { path: icon.path, viewWidth: icon.viewWidth, viewHeight: icon.viewHeight } }),
      ...(tileLabel === undefined ? {} : { tileLabel })
    };
  });
}

function closeQuietly(api: NativeContextMenuPopup, sessionId: string): void {
  try { void Promise.resolve(api.close(sessionId)).catch(() => undefined); } catch { /* Already unavailable. */ }
}

function readPopupTheme(): "dark" | "light" {
  const root = document.documentElement;
  const theme = root.getAttribute("data-theme");
  if (theme === "light") return "light";
  if (theme === "auto") {
    const hint = root.getAttribute("data-system-theme");
    if (hint === "light" || hint === "dark") return hint;
    if (window.matchMedia?.("(prefers-color-scheme: light)").matches) return "light";
  }
  return "dark";
}

export type NativeContextMenuSession = { sessionId: string; dispose: () => void };
let currentSession: { menu: ClipContextMenuState; retire: (notify: boolean) => void } | undefined;

export function hasNativeContextMenuSession(menu: ClipContextMenuState): boolean {
  return currentSession?.menu === menu;
}

/** Retain callbacks only in the originating document; native transports display data. */
export function openNativeContextMenuSession(options: {
  menu: ClipContextMenuState;
  ariaLabel: string;
  onDismiss: () => void;
  onFallback: () => void;
}): NativeContextMenuSession | null {
  const api = getNativeContextMenuPopup();
  if (!api) return null;
  const callbacks = new Map<string, () => void>();
  for (const entry of options.menu.entries) {
    if (entry.kind !== "action") continue;
    // A malformed/ambiguous menu retains its ordinary DOM behavior.
    if (callbacks.has(entry.key)) return null;
    callbacks.set(entry.key, entry.onClick);
  }
  currentSession?.retire(true);
  const sessionId = nextToken();
  const ownerDocumentId = documentId ??= nextToken();
  const payload: NativeContextMenuOpen = {
    sessionId, documentId: ownerDocumentId,
    point: [options.menu.originX, options.menu.originY],
    entries: serializeNativeContextMenuEntries(options.menu.entries),
    theme: readPopupTheme(),
    ariaLabel: options.ariaLabel
  };
  let active = true;
  const win = window as PopupWindow;
  const previousDeliver = win.__clipHostContextMenuDeliver;
  const session = {
    menu: options.menu,
    retire(notify: boolean): void {
      if (!active) return;
      active = false;
      if (currentSession === session) currentSession = undefined;
      window.removeEventListener("pagehide", onPageHide);
      if (win.__clipHostContextMenuDeliver === deliver) win.__clipHostContextMenuDeliver = previousDeliver;
      closeQuietly(api, sessionId);
      if (notify) options.onDismiss();
    }
  };
  const onPageHide = (): void => session.retire(true);
  const deliver = (detail: NativeContextMenuResult): void => {
    if (!active || !detail || detail.sessionId !== sessionId || detail.documentId !== ownerDocumentId) return;
    if (detail.type === "dismiss") { session.retire(true); return; }
    if (detail.type === "fallback") { session.retire(false); options.onFallback(); return; }
    const callback = detail.type === "select" && typeof detail.key === "string" ? callbacks.get(detail.key) : undefined;
    if (!callback) return;
    session.retire(true);
    callback();
  };
  currentSession = session;
  win.__clipHostContextMenuDeliver = deliver;
  window.addEventListener("pagehide", onPageHide);
  void (async () => {
    try { await api.open(payload); }
    catch (error) {
      if (!active) return;
      session.retire(false);
      console.warn("ClipHost native context menu failed", error);
      options.onFallback();
    }
  })();
  return { sessionId, dispose: () => session.retire(false) };
}

/** Bind before ready(), including a state delivered during initial page loading. */
export function subscribeNativeContextMenuState(listener: (detail: NativeContextMenuState | null) => void): () => void {
  const win = window as PopupWindow;
  const previous = win.__clipHostContextMenuState;
  win.__clipHostContextMenuState = listener;
  if (win.__clipHostContextMenuPending !== undefined) listener(win.__clipHostContextMenuPending);
  return () => {
    if (win.__clipHostContextMenuState === listener) win.__clipHostContextMenuState = previous;
  };
}

export const NATIVE_CONTEXT_MENU_MARGIN = 8;
export function measureNativeContextMenuWindow(
  menu: { offsetWidth: number; offsetHeight: number; scrollHeight: number; clientHeight: number },
  workAreaWidthCss: number,
  workAreaHeightCss: number
): { width: number; height: number } {
  const naturalHeight = Math.max(menu.offsetHeight, menu.scrollHeight + menu.offsetHeight - menu.clientHeight);
  return {
    width: Math.max(1, Math.min(workAreaWidthCss, Math.ceil(menu.offsetWidth) + NATIVE_CONTEXT_MENU_MARGIN * 2)),
    height: Math.max(1, Math.min(workAreaHeightCss, Math.ceil(naturalHeight) + NATIVE_CONTEXT_MENU_MARGIN * 2))
  };
}
