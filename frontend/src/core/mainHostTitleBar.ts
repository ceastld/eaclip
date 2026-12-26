import type { ClipHostTitleBarNavItem } from "./clipboardHostTitleBar";
import type { ClipHostTitleBarButtonSpec } from "./clipHostTitleBarTypes";

export const MAIN_HOST_HOME_ROUTE = "/main/home";
export const MAIN_HOST_DATA_ROUTE = "/main/data";
export const MAIN_HOST_SETTINGS_ROUTE = "/main/settings";
export const MAIN_HOST_DOCS_ROUTE = "/main/docs";
export const MAIN_HOST_LAN_ROUTE = "/main/lan";

export const MAIN_HOST_MENU_CONFIG_IDS = ["menu_global", "menu_file", "user"] as const;

/** Primary main-window tabs shown in the custom title bar. */
export const MAIN_HOST_TITLEBAR_NAV: readonly ClipHostTitleBarNavItem[] = [
  { id: "home", to: MAIN_HOST_HOME_ROUTE, label: "首页" },
  { id: "settings", to: `${MAIN_HOST_SETTINGS_ROUTE}/global`, label: "设置" },
  { id: "docs", to: MAIN_HOST_DOCS_ROUTE, label: "帮助" }
];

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

  if (pathname === MAIN_HOST_LAN_ROUTE || pathname.startsWith(`${MAIN_HOST_LAN_ROUTE}/`)) {
    return "局域网互传";
  }

  return "EaClip";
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
