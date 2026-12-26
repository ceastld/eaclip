import type { ClipHostTitleBarButtonSpec } from "./clipHostTitleBarTypes";
import { MAIN_HOST_DOCS_ROUTE, MAIN_HOST_SETTINGS_ROUTE } from "./mainHostTitleBar";

/** @deprecated Legacy clipboard-embedded settings routes; use main host routes. */
export const APP_HOST_SETTINGS_ROUTE = MAIN_HOST_SETTINGS_ROUTE;
export const APP_HOST_DOCS_ROUTE = MAIN_HOST_DOCS_ROUTE;

export const APP_HOST_NAV_ITEMS = [
  { to: APP_HOST_SETTINGS_ROUTE, label: "设置" },
  { to: APP_HOST_DOCS_ROUTE, label: "帮助" }
] as const;

export const DEFAULT_APP_HOST_TITLEBAR_RIGHT: ClipHostTitleBarButtonSpec[] = [
  { id: "pin", kind: "toggle", icon: "pin", tooltip: "固定" },
  { id: "close", kind: "action", icon: "close", tooltip: "隐藏窗口" }
];

export function isAppHostTitleBarRoute(pathname: string): boolean {
  return pathname === "/settings" || pathname.startsWith("/settings/");
}

export function isAppHostSettingsDetailRoute(pathname: string): boolean {
  return pathname.startsWith(`${APP_HOST_SETTINGS_ROUTE}/`) && pathname !== APP_HOST_SETTINGS_ROUTE;
}
