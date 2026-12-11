import type { ReactNode } from "react";
import { ClipItemEditorPanel } from "./ClipItemEditorPanel";

export type ClipEditorMainProps = {
  /** Active clip item id, or null to show empty state */
  itemId: string | null;
  onClose: () => void;
  onSaved: () => void;
  /** Passed to ClipItemEditorPanel */
  persistAfterSave?: boolean;
  enableEscapeClose?: boolean;
  /** Merged after `clip-editor-main` for host layout tweaks */
  className?: string;
  /** `aria-label` on the root `<main>` */
  ariaLabel?: string;
  /** Replace default empty state when `itemId` is null */
  emptyContent?: ReactNode;
};

const defaultAria = "剪贴项编辑";

const defaultEmpty = (
  <div className="clip-editor-empty">
    <p className="clip-editor-empty-title">未选择项目</p>
    <p className="clip-editor-empty-desc">
      传入有效的条目 ID 以开始编辑；在整页编辑器中也可通过侧栏或 URL 参数 <code>?id=</code> 选择条目。
    </p>
  </div>
);

/**
 * Standalone main column for the clip item editor (panel + empty state).
 * Use inside a layout shell or any route; does not include the list sidebar.
 */
export function ClipEditorMain(props: ClipEditorMainProps): JSX.Element {
  const {
    itemId,
    onClose,
    onSaved,
    persistAfterSave = true,
    enableEscapeClose = true,
    className = "",
    ariaLabel = defaultAria,
    emptyContent = defaultEmpty
  } = props;

  const rootClass = ["clip-editor-main", className].filter(Boolean).join(" ");

  return (
    <main className={rootClass} aria-label={ariaLabel}>
      {itemId ? (
        <ClipItemEditorPanel
          itemId={itemId}
          onClose={onClose}
          onSaved={onSaved}
          persistAfterSave={persistAfterSave}
          enableEscapeClose={enableEscapeClose}
        />
      ) : (
        emptyContent
      )}
    </main>
  );
}
