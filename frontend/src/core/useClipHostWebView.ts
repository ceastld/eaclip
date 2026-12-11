import { useEffect, useState } from "react";
import { isClipHostWebView } from "./clipHostEnvironment";

/** Reactive ClipHost WebView detection (re-checks once after mount for late bridge init). */
export function useClipHostWebView(): boolean {
  const [inWebView, setInWebView] = useState(() => isClipHostWebView());

  useEffect(() => {
    const detected = isClipHostWebView();
    if (detected !== inWebView) {
      setInWebView(detected);
    }
  }, [inWebView]);

  return inWebView;
}
