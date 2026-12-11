import { APP_HOST_DOCS_ROUTE } from "./appHostTitleBar";

export type ClipHostTitleBarNavItem = {
  id: string;
  to: string;
  label: string;
  /** When true, hidden first if the title bar left region is too narrow. */
  optionalWhenNarrow?: boolean;
};

/** Primary clipboard-host title bar tabs (left → right). */
export const CLIPBOARD_HOST_NAV_ITEMS: readonly ClipHostTitleBarNavItem[] = [
  { id: "clipboard", to: "/clipboard", label: "剪贴板" },
  { id: "favorites", to: "/favorites", label: "收藏" },
  { id: "settings", to: "/settings", label: "设置" },
  { id: "docs", to: APP_HOST_DOCS_ROUTE, label: "帮助", optionalWhenNarrow: true }
];
