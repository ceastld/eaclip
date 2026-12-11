import type { ClipHostTitleBarButtonSpec } from "./clipHostTitleBarTypes";
import { CLOUD_SYNC_UI_VISIBLE } from "./cloudSyncFeature";
import {
  buildMainHostSettingsConfigRoute,
  MAIN_HOST_DOCS_ROUTE,
  MAIN_HOST_SETTINGS_ROUTE,
  MAIN_HOST_SYNC_ROUTE
} from "./mainHostTitleBar";

/** @deprecated Legacy clipboard-embedded settings routes; use main host routes. */
export const APP_HOST_SETTINGS_ROUTE = MAIN_HOST_SETTINGS_ROUTE;
export const APP_HOST_DOCS_ROUTE = MAIN_HOST_DOCS_ROUTE;
export const APP_HOST_SYNC_ROUTE = MAIN_HOST_SYNC_ROUTE;

const APP_HOST_NAV_ITEMS_ALL = [
  { to: APP_HOST_SETTINGS_ROUTE, label: "设置" },
  { to: APP_HOST_DOCS_ROUTE, label: "帮助" },
  { to: APP_HOST_SYNC_ROUTE, label: "云同步" }
] as const;

export const APP_HOST_NAV_ITEMS = CLOUD_SYNC_UI_VISIBLE
  ? APP_HOST_NAV_ITEMS_ALL
  : APP_HOST_NAV_ITEMS_ALL.filter((item) => item.to !== APP_HOST_SYNC_ROUTE);

export const DEFAULT_APP_HOST_TITLEBAR_RIGHT: ClipHostTitleBarButtonSpec[] = [
  { id: "pin", kind: "toggle", icon: "pin", tooltip: "固定" },
  { id: "close", kind: "action", icon: "close", tooltip: "隐藏窗口" }
];

/** Settings SPA routes shown inside the clipboard host window (title bar: 剪贴板 / 收藏 / 设置). */
export function isClipboardHostSettingsRoute(_pathname: string): boolean {
  return false;
}

/** Docs/help SPA routes shown inside the clipboard host window. */
export function isClipboardHostDocsRoute(_pathname: string): boolean {
  return false;
}

export function isAppHostTitleBarRoute(pathname: string): boolean {
  if (pathname === "/settings" || pathname.startsWith("/settings/")) {
    return true;
  }

  if (pathname === "/sync" || pathname.startsWith("/sync/")) {
    return true;
  }

  return false;
}

export function isAppHostSettingsDetailRoute(pathname: string): boolean {
  return pathname.startsWith(`${APP_HOST_SETTINGS_ROUTE}/`) && pathname !== APP_HOST_SETTINGS_ROUTE;
}

export function buildAppHostSettingsConfigRoute(configId: string): string {
  return buildMainHostSettingsConfigRoute(configId);
}

/** @deprecated Use {@link buildMainHostSettingsConfigRoute}. */
export const buildSettingsHostConfigRoute = buildAppHostSettingsConfigRoute;

/** @deprecated Use {@link isAppHostTitleBarRoute}. */
export const isSettingsHostTitleBarRoute = isAppHostTitleBarRoute;

/** @deprecated Use {@link APP_HOST_SETTINGS_ROUTE}. */
export const SETTINGS_HOST_ROUTE = APP_HOST_SETTINGS_ROUTE;

/** @deprecated Use {@link DEFAULT_APP_HOST_TITLEBAR_RIGHT}. */
export const DEFAULT_SETTINGS_TITLEBAR_RIGHT = DEFAULT_APP_HOST_TITLEBAR_RIGHT;
