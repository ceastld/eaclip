import { CLIP_LIST_HOVER_ACTION_OPTIONS, type ClipListHoverActionKey } from "../core/clipListAppearanceConfig";
import type { ClipListItemHoverPrimaryAction } from "../core/clipListExecuteModeOptions";
import { DesignIcon } from "./DesignIcon";

const ALL_HOVER_ACTIONS: readonly ClipListHoverActionKey[] = CLIP_LIST_HOVER_ACTION_OPTIONS.map(
  (item) => item.key
);

type ClipListItemHoverActionsProps = {
  variant: "standard" | "minimal";
  itemId: string;
  isTop: boolean;
  primaryAction: ClipListItemHoverPrimaryAction;
  visibleActions?: readonly ClipListHoverActionKey[];
  onPrimaryAction: (id: string) => void;
  onEdit: (id: string) => void;
  onTogglePin: (id: string) => void;
  onFavorite?: (id: string) => void;
  onDelete: (id: string) => void;
};

export function ClipListItemHoverActions({
  variant,
  itemId,
  isTop,
  primaryAction,
  visibleActions,
  onPrimaryAction,
  onEdit,
  onTogglePin,
  onFavorite,
  onDelete
}: ClipListItemHoverActionsProps): JSX.Element | null {
  const visible = new Set(visibleActions ?? ALL_HOVER_ACTIONS);
  const showPrimary = visible.has("primary");
  const showEdit = visible.has("edit");
  const showPin = visible.has("pin");
  const showFavorite = visible.has("favorite") && !!onFavorite;
  const showDelete = visible.has("delete");
  if (!showPrimary && !showEdit && !showPin && !showFavorite && !showDelete) {
    return null;
  }

  const groupClass =
    variant === "minimal"
      ? "actions clip-item-actions clip-item-actions--segmented"
      : "actions clip-item-actions";

  return (
    <div
      className={groupClass}
      role="group"
      aria-label="条目操作"
      draggable={false}
      onClick={(e) => e.stopPropagation()}
      onDoubleClick={(e) => e.stopPropagation()}
    >
      {showPrimary ? (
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
      ) : null}
      {showEdit ? (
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
      ) : null}
      {showPin ? (
        <button
          type="button"
          className="item-action-btn"
          aria-label={isTop ? "取消置顶" : "置顶"}
          title={isTop ? "取消置顶" : "置顶"}
          onClick={() => onTogglePin(itemId)}
        >
          <span className="item-action-icon">
            <DesignIcon name={isTop ? "unpin-top" : "pin-top"} className="item-action-fa" />
          </span>
          <span className="item-action-text">{isTop ? "取消置顶" : "置顶"}</span>
        </button>
      ) : null}
      {showFavorite ? (
        <button
          type="button"
          className="item-action-btn"
          aria-label="收藏"
          title="收藏"
          onClick={() => onFavorite?.(itemId)}
        >
          <span className="item-action-icon">
            <DesignIcon name="star" className="item-action-fa" />
          </span>
          <span className="item-action-text">收藏</span>
        </button>
      ) : null}
      {showDelete ? (
        <button
          type="button"
          className="item-action-btn item-action-btn-danger"
          aria-label="删除"
          title="删除"
          onClick={() => onDelete(itemId)}
        >
          <span className="item-action-icon">
            <DesignIcon name="delete" className="item-action-fa" />
          </span>
          <span className="item-action-text">删除</span>
        </button>
      ) : null}
    </div>
  );
}
