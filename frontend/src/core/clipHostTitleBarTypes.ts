/** Built-in chrome button ids understood by ClipHost WPF shell. */
export type ClipHostChromeButtonId =
  | "back"
  | "pin"
  | "collapse"
  | "pause"
  | "close"
  | string;

export type ClipHostTitleBarButtonSpec = {
  id: ClipHostChromeButtonId;
  kind: "toggle" | "action";
  /** Built-in icon id or extension id for custom styling. */
  icon: ClipHostChromeButtonId | string;
  tooltip?: string;
  checked?: boolean;
  enabled?: boolean;
};

export type ClipHostTitleBarChromeSpec = {
  /** WPF overlay / extended title band height (px). */
  titleBarHeightPx?: number;
  /** Center title (panel folder name, etc.). */
  title?: string;
  /** Show main SPA nav tabs (clipboard host). */
  showNav?: boolean;
  /** When true, show back affordance (panel). */
  canGoBack?: boolean;
  /** Right-side buttons; host handles known ids, unknown ids are visual-only unless extended later. */
  rightButtons?: ClipHostTitleBarButtonSpec[];
  /** Show main-window settings search field in the title bar center. */
  showMainHostSearch?: boolean;
  /** DEBUG: dev server / dist load hint in nav row. */
  frontendLoadHint?: string | null;
};

export type ClipHostWindowStateDetail = {
  host: "clipboard" | "panel" | "app" | "main" | "settings";
  isPinned?: boolean;
  isCollapsed?: boolean;
  /** true = clipboard monitor paused (title-bar pause toggle checked). */
  isMonitorPaused?: boolean;
  frontendLoadHint?: string | null;
  quickerRpcStatusText?: string;
  verbRpcStatusText?: string;
  quickerRpcConnected?: boolean;
  verbRpcClientConnected?: boolean;
  verbRpcListenerReady?: boolean;
  closeBehavior?: string;
  showTrayIcon?: boolean;
};

export const CLIP_HOST_TITLE_BAR_HEIGHT_PX = 36;

/** Compact clearance for Win11 rounded corners when WebView paints flush to the window edge. */
export const CLIP_HOST_WINDOW_TOP_SAFE_PX = 4;

export const CLIP_HOST_WINDOW_STATE_EVENT = "clip-host-window-state";
export const CLIP_HOST_TITLEBAR_CHROME_EVENT = "clip-host-titlebar-chrome";
