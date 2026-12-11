import { isComposingKeyboardEvent } from "../core/editableDom";

export type FavoriteTitleRenameTarget = {
  id: string;
  title: string;
};

export type FavoriteTitleRenameDialogProps = {
  target: FavoriteTitleRenameTarget | null;
  title: string;
  busy?: boolean;
  heading?: string;
  ariaLabel?: string;
  onTitleChange: (title: string) => void;
  onClose: () => void;
  onSubmit: () => void;
};

export function FavoriteTitleRenameDialog(props: FavoriteTitleRenameDialogProps): JSX.Element | null {
  const {
    target,
    title,
    busy = false,
    heading = "重命名",
    ariaLabel = "重命名收藏",
    onTitleChange,
    onClose,
    onSubmit
  } = props;

  if (!target) {
    return null;
  }

  return (
    <div className="favorites-rename-overlay" onDoubleClick={() => { if (!busy) onClose(); }}>
      <div
        className="favorites-rename-dialog"
        role="dialog"
        aria-modal="true"
        aria-label={ariaLabel}
        onDoubleClick={(event) => event.stopPropagation()}
      >
        <button type="button" className="favorites-rename-close" aria-label="关闭" onClick={onClose} disabled={busy}>
          ×
        </button>
        <h3>{heading}</h3>
        <input
          type="text"
          value={title}
          maxLength={200}
          disabled={busy}
          onChange={(event) => onTitleChange(event.target.value)}
          onKeyDown={(event) => {
            if (isComposingKeyboardEvent(event.nativeEvent)) return;
            if (event.key === "Enter" && !busy) {
              event.preventDefault();
              onSubmit();
            }
          }}
          autoFocus
        />
        <div className="favorites-rename-actions">
          <button type="button" onClick={onClose} disabled={busy}>
            取消
          </button>
          <button type="button" onClick={onSubmit} disabled={busy}>
            确认
          </button>
        </div>
      </div>
    </div>
  );
}
