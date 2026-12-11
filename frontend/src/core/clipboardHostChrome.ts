import type { ClipHostTitleBarButtonSpec } from "./clipHostTitleBarTypes";
import { postHostWebViewMessage } from "./hostWebViewMessage";

export type ClipboardHostChromePayload = {
  v: 1;
  kind: "clipboardHostChrome";
  route: string;
  isClipboardEditing: boolean;
  /** When true, host removes WS_EX_NOACTIVATE and activates for WebView text input. */
  requestHostKeyboardFocus?: boolean;
  /** Optional title bar chrome (right buttons, nav visibility). */
  title?: string;
  showNav?: boolean;
  rightButtons?: ClipHostTitleBarButtonSpec[];
};

/**
 * Notifies the ClipHost WebView2 shell to adjust window chrome (compact vs expanded size).
 * No-op when not running inside WebView2.
 */
export type ClipboardHostChromeOptions = {
  requestHostKeyboardFocus?: boolean;
  title?: string;
  showNav?: boolean;
  rightButtons?: ClipHostTitleBarButtonSpec[];
};

export function postClipboardHostChrome(
  route: string,
  isClipboardEditing: boolean,
  options?: boolean | ClipboardHostChromeOptions
): void {
  const opts: ClipboardHostChromeOptions =
    typeof options === "boolean" ? { requestHostKeyboardFocus: options } : (options ?? {});
  const payload: ClipboardHostChromePayload = {
    v: 1,
    kind: "clipboardHostChrome",
    route,
    isClipboardEditing,
    ...(opts.requestHostKeyboardFocus === true ? { requestHostKeyboardFocus: true } : {}),
    ...(opts.title !== undefined ? { title: opts.title } : {}),
    ...(opts.showNav !== undefined ? { showNav: opts.showNav } : {}),
    ...(opts.rightButtons !== undefined ? { rightButtons: opts.rightButtons } : {})
  };

  void postHostWebViewMessage(payload, "/api/clip/chrome");
}
