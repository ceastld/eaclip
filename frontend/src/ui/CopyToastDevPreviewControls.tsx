import { useCallback, useEffect, useRef } from "react";
import { useToast } from "./ToastHost";
import {
  COPY_TOAST_DEV_PREVIEW_AUTO_SHOW_IDS,
  COPY_TOAST_DEV_PREVIEW_DURATION_MS,
  COPY_TOAST_DEV_PREVIEW_SHOW_ALL_STAGGER_MS,
  copyToastDevPreviewButtons,
  type CopyToastDevPreviewButton
} from "./copyToastDevPreview";

/** DEV toolbar on the copy-toast overlay preview pane (one click per type). */
export function CopyToastDevPreviewControls(): JSX.Element {
  const { showToast } = useToast();
  const didAutoShowRef = useRef(false);

  const showSample = useCallback(
    (button: CopyToastDevPreviewButton) => {
      showToast({
        kind: "success",
        placement: "bottom-center",
        durationMs: COPY_TOAST_DEV_PREVIEW_DURATION_MS,
        source: "host",
        clipItem: button.item
      });
    },
    [showToast]
  );

  const showAll = useCallback(() => {
    copyToastDevPreviewButtons.forEach((button, index) => {
      window.setTimeout(() => showSample(button), index * COPY_TOAST_DEV_PREVIEW_SHOW_ALL_STAGGER_MS);
    });
  }, [showSample]);

  // Permanent visual tuning surface: mount text/image/file cards once on load.
  useEffect(() => {
    if (didAutoShowRef.current) {
      return;
    }
    didAutoShowRef.current = true;
    const autoButtons = COPY_TOAST_DEV_PREVIEW_AUTO_SHOW_IDS.map((id) =>
      copyToastDevPreviewButtons.find((button) => button.id === id)
    ).filter((button): button is CopyToastDevPreviewButton => button != null);
    autoButtons.forEach((button, index) => {
      window.setTimeout(() => showSample(button), index * COPY_TOAST_DEV_PREVIEW_SHOW_ALL_STAGGER_MS);
    });
  }, [showSample]);

  return (
    <div className="app-dev-copy-toast-toolbar" role="toolbar" aria-label="剪贴板改变提示样例">
      <div className="app-dev-copy-toast-toolbar-label">样例类型</div>
      <div className="app-dev-copy-toast-toolbar-actions">
        {copyToastDevPreviewButtons.map((button) => (
          <button
            key={button.id}
            type="button"
            className="app-dev-copy-toast-type-btn"
            onClick={() => showSample(button)}
          >
            {button.label}
          </button>
        ))}
        <button
          type="button"
          className="app-dev-copy-toast-type-btn app-dev-copy-toast-type-btn--show-all"
          onClick={showAll}
        >
          全部显示
        </button>
      </div>
    </div>
  );
}
