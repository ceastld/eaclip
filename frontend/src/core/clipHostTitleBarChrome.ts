import {
  CLIP_HOST_TITLEBAR_CHROME_EVENT,
  type ClipHostTitleBarChromeSpec
} from "./clipHostTitleBarTypes";
import { resolveClipHostTitleBarProfile } from "./clipHostTitleBarProfile";

type TitleBarChromeListener = (pathname: string, spec: ClipHostTitleBarChromeSpec) => void;

let routePathname = "";
let routeSession: ClipHostTitleBarChromeSpec = {};
const listeners = new Set<TitleBarChromeListener>();

function emitChrome(): void {
  const spec = computeClipHostTitleBarChrome(routePathname);
  window.dispatchEvent(
    new CustomEvent(CLIP_HOST_TITLEBAR_CHROME_EVENT, { detail: spec })
  );
  for (const listener of listeners) {
    listener(routePathname, spec);
  }
}

export function applyClipHostTitleBarPatch(
  base: ClipHostTitleBarChromeSpec,
  patch: ClipHostTitleBarChromeSpec
): ClipHostTitleBarChromeSpec {
  const next: ClipHostTitleBarChromeSpec = { ...base };

  if (patch.titleBarHeightPx !== undefined) {
    next.titleBarHeightPx = patch.titleBarHeightPx;
  }
  if (patch.title !== undefined) {
    if (patch.title === "") {
      delete next.title;
    } else {
      next.title = patch.title;
    }
  }
  if (patch.showNav !== undefined) {
    next.showNav = patch.showNav;
  }
  if (patch.canGoBack !== undefined) {
    next.canGoBack = patch.canGoBack;
  }
  if (patch.rightButtons !== undefined) {
    next.rightButtons = patch.rightButtons;
  }
  if (patch.showMainHostSearch !== undefined) {
    next.showMainHostSearch = patch.showMainHostSearch;
  }
  if (patch.frontendLoadHint !== undefined) {
    next.frontendLoadHint = patch.frontendLoadHint;
  }

  return next;
}

export function computeClipHostTitleBarChrome(pathname: string): ClipHostTitleBarChromeSpec {
  const base = resolveClipHostTitleBarProfile(pathname);
  return applyClipHostTitleBarPatch(base, routeSession);
}

/** Call when the SPA route changes so stale page overrides cannot leak across surfaces. */
export function syncClipHostTitleBarRoute(pathname: string): void {
  routePathname = pathname;
  routeSession = {};
  emitChrome();
}

/**
 * Page-level title bar fields (folder title, settings section label, …).
 * Cleared automatically on {@link syncClipHostTitleBarRoute}.
 */
export function patchClipHostTitleBarSession(patch: ClipHostTitleBarChromeSpec): void {
  routeSession = applyClipHostTitleBarPatch(routeSession, patch);
  emitChrome();
}

export function clearClipHostTitleBarSession(): void {
  routeSession = {};
  emitChrome();
}

/** @deprecated Prefer {@link patchClipHostTitleBarSession} + route sync. Kept for gradual migration. */
export function dispatchClipHostTitleBarChrome(spec: ClipHostTitleBarChromeSpec): void {
  patchClipHostTitleBarSession(spec);
}

export function subscribeClipHostTitleBarChrome(
  listener: (spec: ClipHostTitleBarChromeSpec) => void
): () => void {
  const handler = (ev: Event): void => {
    const detail = (ev as CustomEvent<ClipHostTitleBarChromeSpec>).detail;
    if (!detail || typeof detail !== "object") {
      return;
    }
    listener(detail);
  };
  window.addEventListener(CLIP_HOST_TITLEBAR_CHROME_EVENT, handler as EventListener);
  return () => window.removeEventListener(CLIP_HOST_TITLEBAR_CHROME_EVENT, handler as EventListener);
}

export function subscribeClipHostTitleBarResolved(
  listener: TitleBarChromeListener
): () => void {
  listeners.add(listener);
  listener(routePathname, computeClipHostTitleBarChrome(routePathname));
  return () => {
    listeners.delete(listener);
  };
}
