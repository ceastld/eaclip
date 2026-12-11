/** Host → WebView: clipboard window IsVisible changed (hide / show / reopen). */
export const CeaClipHostVisibilityEvent = "cea-cliphost-visibility";

export type ClipHostVisibilityDetail = {
  visible: boolean;
};

export function subscribeClipHostVisibility(listener: (visible: boolean) => void): () => void {
  const handler = (ev: Event): void => {
    const detail = (ev as CustomEvent<ClipHostVisibilityDetail>).detail;
    if (!detail || typeof detail.visible !== "boolean") {
      return;
    }
    listener(detail.visible);
  };
  window.addEventListener(CeaClipHostVisibilityEvent, handler);
  return () => window.removeEventListener(CeaClipHostVisibilityEvent, handler);
}
