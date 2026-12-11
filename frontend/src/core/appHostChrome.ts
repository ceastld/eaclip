import { patchClipHostTitleBarSession } from "./clipHostTitleBarChrome";
import type { ClipHostTitleBarButtonSpec } from "./clipHostTitleBarTypes";
import { DEFAULT_APP_HOST_TITLEBAR_RIGHT } from "./appHostTitleBar";
import { postHostWebViewMessage } from "./hostWebViewMessage";
import { requestMainHostOpenRoute } from "./mainHostChrome";

export type AppHostChromePayload = {
  v: 1;
  kind: "appHostChrome";
  title?: string;
  canGoBack?: boolean;
  rightButtons?: ClipHostTitleBarButtonSpec[];
};

export type AppHostCommandPayload = {
  v: 1;
  kind: "appHostCommand";
  command: "open";
  route: string;
};

function postWebViewMessage(payload: unknown): void {
  void postHostWebViewMessage(payload, "/api/clip/chrome");
}

export type AppHostChromeOptions = {
  rightButtons?: ClipHostTitleBarButtonSpec[];
};

/** Sync app hub window title/back state to the WPF host chrome. */
export function postAppHostChrome(title: string, options?: AppHostChromeOptions): void {
  const rightButtons = options?.rightButtons ?? DEFAULT_APP_HOST_TITLEBAR_RIGHT;
  const payload: AppHostChromePayload = {
    v: 1,
    kind: "appHostChrome",
    title,
    canGoBack: true,
    rightButtons
  };
  postWebViewMessage(payload);
  patchClipHostTitleBarSession({
    title,
    canGoBack: true,
    showNav: true,
    rightButtons
  });
}

/** Ask the WPF host to open the main window at the given SPA route. */
export function requestAppHostOpenRoute(route: string): void {
  requestMainHostOpenRoute(route);
}

/** @deprecated Use {@link postAppHostChrome}. */
export function postSettingsHostChrome(title: string, options?: AppHostChromeOptions): void {
  postAppHostChrome(title, options);
}
