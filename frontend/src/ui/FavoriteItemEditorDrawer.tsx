import { FavoriteItemEditorPanel } from "./FavoriteItemEditorPanel";

export function FavoriteItemEditorDrawer(props: {
  open: boolean;
  item: { id: string } | null;
  onClose: () => void;
  onSaved: () => void;
}): JSX.Element | null {
  const { open, item, onClose, onSaved } = props;
  if (!open || !item) {
    return null;
  }

  return (
    <div className="clip-item-editor-overlay" role="presentation" onClick={onClose}>
      <div
        className="clip-item-editor-drawer"
        role="dialog"
        aria-modal="true"
        aria-labelledby="favorite-item-editor-title"
        onClick={(e) => e.stopPropagation()}
      >
        <FavoriteItemEditorPanel
          itemId={item.id}
          onClose={onClose}
          onSaved={onSaved}
          persistAfterSave={false}
          enableEscapeClose
        />
      </div>
    </div>
  );
}
