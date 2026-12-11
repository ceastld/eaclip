/** Host → WebView: clear list filters when the clipboard window is hidden (ClipConfig.ClearFilterWhileHide). */
export const CeaClipHostClearFiltersEvent = "cea-cliphost-clear-filters";

export function subscribeClipHostClearFilters(listener: () => void): () => void {
  const handler = (): void => listener();
  window.addEventListener(CeaClipHostClearFiltersEvent, handler);
  return () => window.removeEventListener(CeaClipHostClearFiltersEvent, handler);
}
