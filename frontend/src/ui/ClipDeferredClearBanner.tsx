import type { ClipDeferredClearState } from "../core/apiClient";
import { formatClipDeferredClearLabel } from "../core/useClipDeferredClear";

export function ClipDeferredClearBanner({
  pending,
  secondsLeft,
  busy = false,
  onUndo
}: {
  pending: ClipDeferredClearState;
  secondsLeft: number;
  busy?: boolean;
  onUndo: () => void;
}): JSX.Element {
  return (
    <div className="main-host-data-alert is-notice main-host-data-deferred-clear" role="status">
      <span className="main-host-data-deferred-clear-text">
        {formatClipDeferredClearLabel(pending)}
        {secondsLeft > 0 ? ` · ${secondsLeft} 秒后永久删除` : " · 即将永久删除"}
      </span>
      <button
        type="button"
        className="main-host-data-link main-host-data-deferred-clear-undo"
        disabled={busy}
        onClick={onUndo}
      >
        撤销
      </button>
    </div>
  );
}
