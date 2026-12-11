import { CLOUD_SYNC_UI_VISIBLE } from "./cloudSyncFeature";
import { MOBILE_SYNC_UI_VISIBLE } from "./mobileSyncFeature";
import {
  buildMainHostSettingsConfigRoute,
  MAIN_HOST_DATA_ROUTE,
  MAIN_HOST_DOCS_ROUTE,
  MAIN_HOST_HOME_ROUTE,
  MAIN_HOST_LAN_ROUTE,
  MAIN_HOST_MENU_CONFIG_IDS,
  MAIN_HOST_SETTINGS_ROUTE,
  MAIN_HOST_SYNC_ROUTE
} from "./mainHostTitleBar";
import type { FaIconGlyph } from "../ui/clipListItemFaIcons";
import { faLightComment, faLightPaste } from "../ui/clipListItemFaIcons";
import {
  faLightBolt,
  faLightClipboard,
  faLightCloud,
  faLightHdd,
  faLightHome,
  faLightListOl,
  faLightFont,
  faLightPalette,
  faLightQuestionCircle,
  faLightWindowMaximize
} from "../ui/mainHostSidebarIcons";

export const MAIN_HOST_MENU_SETTINGS_ROUTE = `${MAIN_HOST_SETTINGS_ROUTE}/menu_global`;

export type MainHostSidebarNavItem = {
  readonly id: string;
  readonly label: string;
  readonly to: string;
  readonly end?: boolean;
  readonly icon: FaIconGlyph;
  /** Extra paths that should keep this nav item highlighted. */
  readonly matchPaths?: readonly string[];
};

const SETTINGS_NAV_SPECS: readonly {
  id: string;
  label: string;
  icon: FaIconGlyph;
  matchPaths?: readonly string[];
}[] = [
  { id: "global", label: "个性化", icon: faLightPalette },
  { id: "trigger", label: "触发", icon: faLightBolt },
  { id: "quickPaste", label: "便捷粘贴", icon: faLightPaste },
  { id: "clip", label: "剪贴板", icon: faLightClipboard },
  { id: "mobileSync", label: "手机同步", icon: faLightComment },
  { id: "panel", label: "面板", icon: faLightWindowMaximize },
  { id: "textAction", label: "文本操作", icon: faLightFont }
];

export function buildMainHostSidebarNav(availableConfigIds: ReadonlySet<string>): MainHostSidebarNavItem[] {
  const items: MainHostSidebarNavItem[] = [
    { id: "home", label: "首页", to: MAIN_HOST_HOME_ROUTE, end: true, icon: faLightHome },
    { id: "lan", label: "局域网互传", to: MAIN_HOST_LAN_ROUTE, end: true, icon: faLightComment }
  ];

  for (const spec of SETTINGS_NAV_SPECS) {
    if (spec.id === "mobileSync" && !MOBILE_SYNC_UI_VISIBLE) { continue; }
    if (availableConfigIds.has(spec.id)) {
      items.push({
        ...spec,
        to: buildMainHostSettingsConfigRoute(spec.id)
      });
    }
  }

  if (MAIN_HOST_MENU_CONFIG_IDS.some((id) => availableConfigIds.has(id))) {
    const menuEntryIds = MAIN_HOST_MENU_CONFIG_IDS.filter((id) => availableConfigIds.has(id));
    items.push({
      id: "menu",
      label: "菜单",
      to: buildMainHostSettingsConfigRoute(menuEntryIds[0] ?? "menu_global"),
      icon: faLightListOl,
      matchPaths: menuEntryIds.map((id) => buildMainHostSettingsConfigRoute(id))
    });
  }

  if (CLOUD_SYNC_UI_VISIBLE) {
    items.push({
      id: "sync",
      label: "云同步",
      to: MAIN_HOST_SYNC_ROUTE,
      end: true,
      icon: faLightCloud
    });
  }

  items.push(
    { id: "docs", label: "帮助", to: MAIN_HOST_DOCS_ROUTE, end: true, icon: faLightQuestionCircle },
    { id: "data", label: "数据管理", to: MAIN_HOST_DATA_ROUTE, end: true, icon: faLightHdd }
  );

  return items;
}

export function isMainHostSidebarNavActive(
  pathname: string,
  item: MainHostSidebarNavItem,
  linkActive: boolean
): boolean {
  if (linkActive) {
    return true;
  }

  return item.matchPaths?.some((path) => pathname === path || pathname.startsWith(`${path}/`)) ?? false;
}
