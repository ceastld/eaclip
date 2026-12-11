import type { ClipHostTitleBarButtonSpec } from "./clipHostTitleBarTypes";
import { CLOUD_SYNC_UI_VISIBLE } from "./cloudSyncFeature";

/** Super-panel host settings SPA root (not the `/settings/panel` config category). */
export const PANEL_SETTINGS_ROUTE = "/panel/settings";

/** Favor cloud sync management inside the panel host window. */
export const PANEL_CLOUD_SYNC_ROUTE = "/panel/sync";

export const PANEL_CLOUD_SYNC_BUTTON: ClipHostTitleBarButtonSpec = {
  id: "cloud-sync",
  kind: "action",
  icon: "cloud-sync",
  tooltip: "云同步"
};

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
  ...(CLOUD_SYNC_UI_VISIBLE ? [PANEL_CLOUD_SYNC_BUTTON] : []),
  PANEL_SETTINGS_BUTTON,
  ...PANEL_TITLEBAR_UTILITY_BUTTONS
];

/** Sub-routes (settings, cloud sync): back + pin + close only. */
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

export function isPanelHostCloudSyncRoute(pathname: string): boolean {
  return pathname === PANEL_CLOUD_SYNC_ROUTE || pathname.startsWith(`${PANEL_CLOUD_SYNC_ROUTE}/`);
}

export function isPanelHostSubChromeRoute(pathname: string): boolean {
  return isPanelHostSettingsRoute(pathname) || isPanelHostCloudSyncRoute(pathname);
}

export function buildPanelSettingsConfigRoute(configId: string): string {
  return `${PANEL_SETTINGS_ROUTE}/${encodeURIComponent(configId)}`;
}

const PANEL_HOST_QUERY_KEYS = ["embed", "favorId", "folderId"] as const;

/** Preserve panel-host deep-link params when navigating to /panel/settings or /panel/sync. */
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
