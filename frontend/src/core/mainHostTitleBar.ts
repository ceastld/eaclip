import type { ClipHostTitleBarNavItem } from "./clipboardHostTitleBar";
import type { ClipHostTitleBarButtonSpec } from "./clipHostTitleBarTypes";
import { CLOUD_SYNC_UI_VISIBLE } from "./cloudSyncFeature";
export const MAIN_HOST_HOME_ROUTE = "/main/home";
export const MAIN_HOST_DATA_ROUTE = "/main/data";
export const MAIN_HOST_SETTINGS_ROUTE = "/main/settings";
export const MAIN_HOST_DOCS_ROUTE = "/main/docs";
export const MAIN_HOST_SYNC_ROUTE = "/main/sync";
export const MAIN_HOST_LAN_ROUTE = "/main/lan";

export const MAIN_HOST_MENU_CONFIG_IDS = ["menu_global", "menu_file", "user"] as const;

export type MainHostNavItem = {
  readonly to: string;
  readonly label: string;
  readonly section?: "primary" | "settings";
};

const MAIN_HOST_TITLEBAR_NAV_ALL: readonly ClipHostTitleBarNavItem[] = [
  { id: "home", to: MAIN_HOST_HOME_ROUTE, label: "首页" },
  { id: "settings", to: `${MAIN_HOST_SETTINGS_ROUTE}/global`, label: "设置" },
  { id: "docs", to: MAIN_HOST_DOCS_ROUTE, label: "帮助" },
  { id: "sync", to: MAIN_HOST_SYNC_ROUTE, label: "云同步", optionalWhenNarrow: true }
];

/** Primary main-window tabs shown in the custom title bar. */
export const MAIN_HOST_TITLEBAR_NAV = CLOUD_SYNC_UI_VISIBLE
  ? MAIN_HOST_TITLEBAR_NAV_ALL
  : MAIN_HOST_TITLEBAR_NAV_ALL.filter((item) => item.id !== "sync");

const MAIN_HOST_NAV_ITEMS_ALL: readonly MainHostNavItem[] = [
  { to: MAIN_HOST_HOME_ROUTE, label: "首页", section: "primary" },
  { to: MAIN_HOST_LAN_ROUTE, label: "局域网互传", section: "primary" },
  { to: `${MAIN_HOST_SETTINGS_ROUTE}/global`, label: "个性化", section: "settings" },
  { to: `${MAIN_HOST_SETTINGS_ROUTE}/trigger`, label: "触发", section: "settings" },
  { to: `${MAIN_HOST_SETTINGS_ROUTE}/quickPaste`, label: "便捷粘贴", section: "settings" },
  { to: `${MAIN_HOST_SETTINGS_ROUTE}/clip`, label: "剪贴板", section: "settings" },
  { to: `${MAIN_HOST_SETTINGS_ROUTE}/panel`, label: "面板", section: "settings" },
  { to: `${MAIN_HOST_SETTINGS_ROUTE}/menu_global`, label: "菜单", section: "settings" },
  { to: MAIN_HOST_DOCS_ROUTE, label: "帮助", section: "primary" },
  { to: MAIN_HOST_SYNC_ROUTE, label: "云同步", section: "primary" }
];

export const MAIN_HOST_NAV_ITEMS = CLOUD_SYNC_UI_VISIBLE
  ? MAIN_HOST_NAV_ITEMS_ALL
  : MAIN_HOST_NAV_ITEMS_ALL.filter((item) => item.to !== MAIN_HOST_SYNC_ROUTE);

export const MAIN_HOST_TITLEBAR_RIGHT: ClipHostTitleBarButtonSpec[] = [
  { id: "close", kind: "action", icon: "close", tooltip: "隐藏窗口" }
];

export function isMainHostHomeRoute(pathname: string): boolean {
  return pathname === MAIN_HOST_HOME_ROUTE || pathname === "/main";
}

export function resolveMainHostTitleBarRightButtons(_pathname: string): ClipHostTitleBarButtonSpec[] {
  return MAIN_HOST_TITLEBAR_RIGHT;
}

export function isMainHostTitleBarRoute(pathname: string): boolean {
  return pathname === "/main" || pathname.startsWith("/main/");
}

export function isMainHostSettingsRoute(pathname: string): boolean {
  return pathname === MAIN_HOST_SETTINGS_ROUTE || pathname.startsWith(`${MAIN_HOST_SETTINGS_ROUTE}/`);
}

export function isMainHostSettingsDetailRoute(pathname: string): boolean {
  return pathname.startsWith(`${MAIN_HOST_SETTINGS_ROUTE}/`) && pathname !== MAIN_HOST_SETTINGS_ROUTE;
}

export function resolveMainHostTitleBarPageTitle(_pathname: string): string {
  return "";
}

export function resolveMainHostTitleBarContextLabel(pathname: string): string {
  if (pathname === MAIN_HOST_HOME_ROUTE) {
    return "首页";
  }

  if (isMainHostMenuSettingsPath(pathname)) {
    return "菜单";
  }

  if (isMainHostSettingsRoute(pathname)) {
    return "设置";
  }

  if (pathname === MAIN_HOST_DATA_ROUTE || pathname.startsWith(`${MAIN_HOST_DATA_ROUTE}/`)) {
    return "数据";
  }

  if (pathname === MAIN_HOST_DOCS_ROUTE || pathname.startsWith(`${MAIN_HOST_DOCS_ROUTE}/`)) {
    return "帮助";
  }

  if (pathname === MAIN_HOST_SYNC_ROUTE || pathname.startsWith(`${MAIN_HOST_SYNC_ROUTE}/`)) {
    return "云同步";
  }

  if (pathname === MAIN_HOST_LAN_ROUTE || pathname.startsWith(`${MAIN_HOST_LAN_ROUTE}/`)) {
    return "局域网互传";
  }

  return "BetterClip";
}

export function buildMainHostSettingsConfigRoute(configId: string): string {
  return `${MAIN_HOST_SETTINGS_ROUTE}/${encodeURIComponent(configId)}`;
}

export function isMainHostMenuSettingsPath(pathname: string): boolean {
  return MAIN_HOST_MENU_CONFIG_IDS.some(
    (id) =>
      pathname === buildMainHostSettingsConfigRoute(id)
      || pathname.startsWith(`${buildMainHostSettingsConfigRoute(id)}/`)
  );
}

/** Maps legacy `/settings/*` paths to main host routes. */
export function migrateLegacySettingsRoute(pathname: string): string | null {
  if (pathname === "/settings") {
    return MAIN_HOST_SETTINGS_ROUTE;
  }
  if (pathname.startsWith("/settings/")) {
    return `/main${pathname}`;
  }
  if (pathname === "/docs" || pathname.startsWith("/docs/")) {
    return `/main${pathname}`;
  }
  if (pathname === "/sync" || pathname.startsWith("/sync/")) {
    return `/main${pathname}`;
  }
  return null;
}
