import type { NavigateFunction } from "react-router-dom";
import { postClipboardHostChrome } from "./clipboardHostChrome";

/** Clipboard-host primary titlebar tabs that stay mounted while switching. */

export type ClipHostPrimaryTabRoute = "/clipboard" | "/favorites";

export function isClipHostClipboardRoute(pathname: string): boolean {
  return pathname === "/clipboard" || pathname.startsWith("/clipboard/");
}

export function isClipHostFavoritesRoute(pathname: string): boolean {
  return pathname === "/favorites" || pathname.startsWith("/favorites/");
}

export function isClipHostPrimaryTabRoute(pathname: string): boolean {
  return isClipHostClipboardRoute(pathname) || isClipHostFavoritesRoute(pathname);
}

/** Next primary tab for Tab / Shift+Tab (two tabs → toggle; reverse kept for symmetry). */
export function resolveClipHostPrimaryTabToggle(
  pathname: string,
  reverse = false
): ClipHostPrimaryTabRoute | null {
  if (!isClipHostPrimaryTabRoute(pathname)) {
    return null;
  }

  const onClipboard = isClipHostClipboardRoute(pathname);
  if (reverse) {
    return onClipboard ? "/favorites" : "/clipboard";
  }

  return onClipboard ? "/favorites" : "/clipboard";
}

/**
 * Switch 剪贴板 ↔ 收藏 (same path as titlebar NavLink click).
 * Returns false when not on a primary tab route.
 */
export function switchClipHostPrimaryTab(
  navigate: NavigateFunction,
  pathname: string,
  reverse = false
): boolean {
  const next = resolveClipHostPrimaryTabToggle(pathname, reverse);
  if (!next) {
    return false;
  }

  navigate(next);
  postClipboardHostChrome(next, false);
  return true;
}

export type ClipHostPrimaryTabsApi = {
  /** Host no-focus / WPF PreviewKeyDown → ExecuteScript. */
  switchTab: (reverse?: boolean) => boolean;
};

declare global {
  interface Window {
    __clipHostPrimaryTabs?: ClipHostPrimaryTabsApi;
  }
}
