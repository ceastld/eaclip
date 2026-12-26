import type { ClipHostTitleBarButtonSpec } from "./clipHostTitleBarTypes";

/** Super-panel host settings SPA root (not the `/settings/panel` config category). */
export const PANEL_SETTINGS_ROUTE = "/panel/settings";

export const PANEL_SETTINGS_BUTTON: ClipHostTitleBarButtonSpec = {
  id: "settings",
  kind: "action",
  icon: "settings",
  tooltip: "面板设置"
};

const PANEL_TITLEBAR_UTILITY_BUTTONS: ClipHostTitleBarButtonSpec[] = [
  { id: "pin", kind: "toggle", icon: "pin", tooltip: "固定" },
  { id: "close", kind: "action", icon: "close", tooltip: "隐藏窗口" }
];

export const DEFAULT_PANEL_TITLEBAR_RIGHT: ClipHostTitleBarButtonSpec[] = [
  PANEL_SETTINGS_BUTTON,
  ...PANEL_TITLEBAR_UTILITY_BUTTONS
];

/** Settings uses the back button with pin and close. */
export const PANEL_TITLEBAR_RIGHT_ON_SETTINGS: ClipHostTitleBarButtonSpec[] = [
  { id: "pin", kind: "toggle", icon: "pin", tooltip: "固定" },
  { id: "close", kind: "action", icon: "close", tooltip: "隐藏窗口" }
];

export function isPanelHostTitleBarRoute(pathname: string): boolean {
  return pathname === "/panel" || pathname.startsWith("/panel/");
}

export function isPanelHostSettingsRoute(pathname: string): boolean {
  return pathname === PANEL_SETTINGS_ROUTE || pathname.startsWith(`${PANEL_SETTINGS_ROUTE}/`);
}

export function buildPanelSettingsConfigRoute(configId: string): string {
  return `${PANEL_SETTINGS_ROUTE}/${encodeURIComponent(configId)}`;
}

const PANEL_HOST_QUERY_KEYS = ["embed", "favorId", "folderId"] as const;

/** Preserve panel-host deep-link params when navigating between the panel and its settings. */
export function buildPanelHostRoute(pathname: string, currentSearch: string): string {
  const incoming = new URLSearchParams(currentSearch);
  const next = new URLSearchParams();
  for (const key of PANEL_HOST_QUERY_KEYS) {
    const value = incoming.get(key);
    if (value) {
      next.set(key, value);
    }
  }
  const qs = next.toString();
  return qs ? `${pathname}?${qs}` : pathname;
}
