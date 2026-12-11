import type { FavoriteFolderDeleteStats } from "./favoritesDeleteUtils";
import { buildFavoriteFolderDeleteMessage } from "./favoritesDeleteUtils";

export type FavoriteDeleteConfirmDialogProps = {
  folderTitle: string;
  stats: FavoriteFolderDeleteStats;
  onConfirm: () => void;
  onCancel: () => void;
};

export function FavoriteDeleteConfirmDialog(props: FavoriteDeleteConfirmDialogProps): JSX.Element {
  const { folderTitle, stats, onConfirm, onCancel } = props;
  const { title, lines } = buildFavoriteFolderDeleteMessage(folderTitle, stats);

  return (
    <div
      className="clip-clear-dialog-overlay favorites-delete-dialog-overlay"
      role="presentation"
      onClick={onCancel}
    >
      <div
        className="clip-clear-dialog favorites-delete-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="favorites-delete-dialog-title"
        onClick={(e) => e.stopPropagation()}
      >
        <div id="favorites-delete-dialog-title" className="clip-clear-dialog-title">
          {title}
        </div>
        <div className="clip-clear-dialog-desc favorites-delete-dialog-stats">
          {lines.map((line) => (
            <p key={line}>{line}</p>
          ))}
        </div>
        <div className="clip-clear-dialog-actions">
          <button type="button" className="clip-clear-dialog-btn" onClick={onCancel}>
            取消
          </button>
          <button type="button" className="clip-clear-dialog-btn danger" onClick={onConfirm}>
            删除
          </button>
        </div>
      </div>
    </div>
  );
}
