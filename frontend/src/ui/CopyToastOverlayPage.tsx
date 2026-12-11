import { useEffect } from "react";
import { postCopyToastOverlayIdle } from "../core/clipHostToast";
import { isDevPreviewShellEnabled, isTauriClipHost } from "../core/clipHostEnvironment";
import { CopyToastDevPreviewControls } from "./CopyToastDevPreviewControls";

/** Transparent overlay route for the host WebView toast window. */
export function CopyToastOverlayPage(): JSX.Element {
  const showDevToolbar = isDevPreviewShellEnabled();

  useEffect(() => {
    document.documentElement.classList.add("cliphost-copy-toast-overlay");
    // C# warms this surface before use. Rust creates it for a pending toast,
    // so an initial empty-stack notification would cancel that first toast.
    if (!isTauriClipHost()) {
      postCopyToastOverlayIdle();
    }
    return () => document.documentElement.classList.remove("cliphost-copy-toast-overlay");
  }, []);

  return (
    <div
      className={[
        "copy-toast-overlay-page",
        showDevToolbar ? "copy-toast-overlay-page--dev" : ""
      ]
        .filter(Boolean)
        .join(" ")}
    >
      {showDevToolbar ? <CopyToastDevPreviewControls /> : null}
      <div className="copy-toast-overlay-root" aria-hidden={!showDevToolbar} />
    </div>
  );
}
