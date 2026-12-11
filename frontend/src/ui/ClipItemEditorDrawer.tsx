import { ClipItemEditorPanel } from "./ClipItemEditorPanel";

export function ClipItemEditorDrawer(props: {
  open: boolean;
  itemId: string | null;
  onClose: () => void;
  onSaved: () => void;
}): JSX.Element | null {
  const { open, itemId, onClose, onSaved } = props;
  if (!open || !itemId) {
    return null;
  }

  return (
    <div
      className="clip-item-editor-overlay"
      role="presentation"
      onClick={onClose}
    >
      <div
        className="clip-item-editor-drawer"
        role="dialog"
        aria-modal="true"
        aria-labelledby="clip-item-editor-title"
        onClick={(e) => e.stopPropagation()}
      >
        <ClipItemEditorPanel
          itemId={itemId}
          onClose={onClose}
          onSaved={onSaved}
          persistAfterSave={false}
          enableEscapeClose
        />
      </div>
    </div>
  );
}
