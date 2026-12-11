import {
  DEFAULT_PANEL_TITLEBAR_RIGHT,
  isPanelHostCloudSyncRoute,
  isPanelHostSettingsRoute,
  isPanelHostTitleBarRoute,
  PANEL_TITLEBAR_RIGHT_ON_SETTINGS
} from "./panelHostTitleBar";
import {
  DEFAULT_APP_HOST_TITLEBAR_RIGHT,
  isAppHostSettingsDetailRoute,
  isAppHostTitleBarRoute
} from "./appHostTitleBar";
import {
  resolveMainHostTitleBarPageTitle,
  resolveMainHostTitleBarRightButtons,
  isMainHostTitleBarRoute
} from "./mainHostTitleBar";
import type { ClipHostTitleBarButtonSpec, ClipHostTitleBarChromeSpec } from "./clipHostTitleBarTypes";

export const DEFAULT_CLIPBOARD_TITLEBAR_RIGHT: ClipHostTitleBarButtonSpec[] = [
  { id: "super-menu", kind: "action", icon: "super-menu", tooltip: "超级菜单" },
  { id: "collapse", kind: "toggle", icon: "collapse", tooltip: "折叠窗口" },
  { id: "pin", kind: "toggle", icon: "pin", tooltip: "固定" },
  {
    id: "pause",
    kind: "toggle",
    icon: "pause",
    tooltip: "暂停剪贴板采集",
    checked: false
  },
  { id: "close", kind: "action", icon: "close", tooltip: "隐藏窗口" }
];

/** Route-derived title bar chrome — always a complete spec for the active host surface. */
export function resolveClipHostTitleBarProfile(pathname: string): ClipHostTitleBarChromeSpec {
  if (isPanelHostSettingsRoute(pathname)) {
    return {
      title: "面板设置",
      canGoBack: true,
      showNav: false,
      rightButtons: PANEL_TITLEBAR_RIGHT_ON_SETTINGS
    };
  }

  if (isPanelHostCloudSyncRoute(pathname)) {
    return {
      title: "云同步",
      canGoBack: true,
      showNav: false,
      rightButtons: PANEL_TITLEBAR_RIGHT_ON_SETTINGS
    };
  }

  if (isPanelHostTitleBarRoute(pathname)) {
    return {
      title: "",
      canGoBack: false,
      showNav: false,
      rightButtons: DEFAULT_PANEL_TITLEBAR_RIGHT
    };
  }

  if (isAppHostTitleBarRoute(pathname)) {
    return {
      title: isAppHostSettingsDetailRoute(pathname) ? "设置" : "",
      canGoBack: true,
      showNav: true,
      rightButtons: DEFAULT_APP_HOST_TITLEBAR_RIGHT
    };
  }

  if (isMainHostTitleBarRoute(pathname)) {
    return {
      title: resolveMainHostTitleBarPageTitle(pathname),
      canGoBack: false,
      showNav: false,
      showMainHostSearch: true,
      rightButtons: resolveMainHostTitleBarRightButtons(pathname)
    };
  }

  return {
    showNav: true,
    canGoBack: false,
    rightButtons: DEFAULT_CLIPBOARD_TITLEBAR_RIGHT
  };
}
