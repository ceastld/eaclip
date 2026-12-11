import type { ClipListItemHoverPrimaryAction } from "../core/clipListExecuteModeOptions";
import { DesignIcon } from "./DesignIcon";

type FavoriteListItemHoverActionsProps = {
  itemId: string;
  isFolder: boolean;
  primaryAction: ClipListItemHoverPrimaryAction;
  onPrimaryAction: (id: string) => void;
  onEdit: (id: string) => void;
  onDelete: (id: string) => void;
};

export function FavoriteListItemHoverActions({
  itemId,
  isFolder,
  primaryAction,
  onPrimaryAction,
  onEdit,
  onDelete
}: FavoriteListItemHoverActionsProps): JSX.Element {
  return (
    <div
      className="actions clip-item-actions"
      role="group"
      aria-label="条目操作"
      draggable={false}
      onClick={(e) => e.stopPropagation()}
      onDoubleClick={(e) => e.stopPropagation()}
    >
      {!isFolder && (
        <button
          type="button"
          className="item-action-btn"
          aria-label={primaryAction.ariaLabel}
          title={primaryAction.title}
          onClick={() => onPrimaryAction(itemId)}
        >
          <span className="item-action-icon">
            <DesignIcon name={primaryAction.kind === "copy" ? "copy" : "paste"} className="item-action-fa" />
          </span>
          <span className="item-action-text">{primaryAction.label}</span>
        </button>
      )}
      <button
        type="button"
        className="item-action-btn"
        aria-label="编辑"
        title="编辑"
        onClick={(e) => {
          e.stopPropagation();
          onEdit(itemId);
        }}
      >
        <span className="item-action-icon">
          <DesignIcon name="edit" className="item-action-fa" />
        </span>
        <span className="item-action-text">编辑</span>
      </button>
      <button
        type="button"
        className="item-action-btn item-action-btn-danger"
        aria-label="移除"
        title="移除"
        onClick={(e) => {
          e.stopPropagation();
          onDelete(itemId);
        }}
      >
        <span className="item-action-icon">
          <DesignIcon name="delete" className="item-action-fa" />
        </span>
        <span className="item-action-text">移除</span>
      </button>
    </div>
  );
}
