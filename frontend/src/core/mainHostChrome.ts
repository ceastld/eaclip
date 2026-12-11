import { patchClipHostTitleBarSession } from "./clipHostTitleBarChrome";
import type { ClipHostTitleBarButtonSpec } from "./clipHostTitleBarTypes";
import { postHostWebViewMessage } from "./hostWebViewMessage";
import { MAIN_HOST_TITLEBAR_RIGHT } from "./mainHostTitleBar";

export type MainHostChromePayload = {
  v: 1;
  kind: "mainHostChrome";
  title?: string;
  canGoBack?: boolean;
  rightButtons?: ClipHostTitleBarButtonSpec[];
};

export type MainHostCommandName =
  | "openClipboard"
  | "openPanel"
  | "openMenu"
  | "openLog"
  | "restart"
  | "exit"
  | "setCloseBehavior"
  | "setShowTrayIcon";

export type MainHostCommandPayload = {
  v: 1;
  kind: "mainHostCommand";
  command: MainHostCommandName;
  menu?: string;
  behavior?: "minimizeToTray" | "exitApplication";
  show?: boolean;
};

function postWebViewMessage(payload: unknown): void {
  void postHostWebViewMessage(payload, "/api/clip/chrome");
}

export type MainHostChromeOptions = {
  rightButtons?: ClipHostTitleBarButtonSpec[];
};

export function postMainHostChrome(title: string, options?: MainHostChromeOptions): void {
  const rightButtons = options?.rightButtons ?? MAIN_HOST_TITLEBAR_RIGHT;
  const payload: MainHostChromePayload = {
    v: 1,
    kind: "mainHostChrome",
    title,
    canGoBack: false,
    rightButtons
  };
  postWebViewMessage(payload);
  patchClipHostTitleBarSession({
    title,
    canGoBack: false,
    rightButtons
  });
}

export function postMainHostCommand(
  command: MainHostCommandName,
  extras?: Pick<MainHostCommandPayload, "menu" | "behavior" | "show">
): void {
  const payload: MainHostCommandPayload = {
    v: 1,
    kind: "mainHostCommand",
    command,
    ...extras
  };
  postWebViewMessage(payload);
}

/** Ask the clipboard host to open the main window at the given SPA route. */
export function requestMainHostOpenRoute(route: string): void {
  const payload = {
    v: 1 as const,
    kind: "appHostCommand" as const,
    command: "open" as const,
    route
  };
  postWebViewMessage(payload);
}
