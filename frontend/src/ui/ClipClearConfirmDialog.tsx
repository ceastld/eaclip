export type ClipClearScope = "all" | "nonTop";

const SCOPE_COPY: Record<
  ClipClearScope,
  { title: string; description: string; confirmLabel: string; confirmClass: string }
> = {
  all: {
    title: "清空全部剪贴板历史",
    description:
      "将立即从列表中隐藏全部记录（含置顶）。约 5 秒内可撤销；超时后才会永久删除，且无法恢复。",
    confirmLabel: "确认清空全部",
    confirmClass: "danger"
  },
  nonTop: {
    title: "清空非置顶记录",
    description:
      "将立即从列表中隐藏所有非置顶记录。约 5 秒内可撤销；超时后才会永久删除，且无法恢复。",
    confirmLabel: "确认清空非置顶",
    confirmClass: "warn"
  }
};

export function ClipClearConfirmDialog({
  open,
  scope,
  busy = false,
  onClose,
  onConfirm
}: {
  open: boolean;
  scope: ClipClearScope;
  busy?: boolean;
  onClose: () => void;
  onConfirm: (scope: ClipClearScope) => void;
}): JSX.Element | null {
  if (!open) {
    return null;
  }

  const copy = SCOPE_COPY[scope];

  return (
    <div className="clip-clear-dialog-overlay" role="presentation" onClick={() => !busy && onClose()}>
      <div
        className="clip-clear-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="clip-clear-confirm-title"
        onClick={(event) => event.stopPropagation()}
      >
        <div id="clip-clear-confirm-title" className="clip-clear-dialog-title">
          {copy.title}
        </div>
        <p className="clip-clear-dialog-desc">{copy.description}</p>
        <div className="clip-clear-dialog-actions">
          <button type="button" className="clip-clear-dialog-btn" disabled={busy} onClick={onClose}>
            取消
          </button>
          <button
            type="button"
            className={`clip-clear-dialog-btn ${copy.confirmClass}`}
            disabled={busy}
            onClick={() => onConfirm(scope)}
          >
            {busy ? "处理中…" : copy.confirmLabel}
          </button>
        </div>
      </div>
    </div>
  );
}
