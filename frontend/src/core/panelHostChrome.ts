import { patchClipHostTitleBarSession } from "./clipHostTitleBarChrome";
import type { ClipHostTitleBarButtonSpec } from "./clipHostTitleBarTypes";
import { postHostWebViewMessage } from "./hostWebViewMessage";

export type PanelHostChromePayload = {
  v: 1;
  kind: "panelHostChrome";
  title?: string;
  canGoBack?: boolean;
  currentFolderId?: string;
  rightButtons?: ClipHostTitleBarButtonSpec[];
};

export type PanelHostCommandPayload = {
  v: 1;
  kind: "panelHostCommand";
  command: "close" | "back" | "settings" | "refresh";
};

function postWebViewMessage(payload: unknown): void {
  void postHostWebViewMessage(payload, "/api/clip/chrome");
}

/** Sync panel folder title/back state/current folder id to the WPF host chrome. */
export type PanelHostChromeOptions = {
  currentFolderId?: string;
  rightButtons?: ClipHostTitleBarButtonSpec[];
};

export function postPanelHostChrome(
  title: string,
  canGoBack: boolean,
  options?: string | PanelHostChromeOptions
): void {
  const opts: PanelHostChromeOptions =
    typeof options === "string" ? { currentFolderId: options } : (options ?? {});
  const payload: PanelHostChromePayload = {
    v: 1,
    kind: "panelHostChrome",
    title,
    canGoBack,
    ...(opts.currentFolderId !== undefined ? { currentFolderId: opts.currentFolderId } : {}),
    ...(opts.rightButtons !== undefined ? { rightButtons: opts.rightButtons } : {})
  };
  postWebViewMessage(payload);
  patchClipHostTitleBarSession({
    title,
    canGoBack,
    showNav: false,
    ...(opts.rightButtons !== undefined ? { rightButtons: opts.rightButtons } : {})
  });
}

export function postPanelHostCommand(command: PanelHostCommandPayload["command"]): void {
  const payload: PanelHostCommandPayload = {
    v: 1,
    kind: "panelHostCommand",
    command
  };
  postWebViewMessage(payload);
}

/** Dispatched when host or UI requests panel settings (Web SPA navigates to {@link PANEL_SETTINGS_ROUTE}). */
export const PANEL_HOST_SETTINGS_EVENT = "panel-host-settings";

export function dispatchPanelHostSettingsNavigate(): void {
  window.dispatchEvent(new CustomEvent(PANEL_HOST_SETTINGS_EVENT));
}
