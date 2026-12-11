import type { MouseEvent } from "react";
import { getPathFileName } from "./favoritesItemUtils";
import { IconControl } from "./IconControl";

const defaultPreviewLimit = 8;

export interface FavoriteFilePathChipsProps {
  paths: string[];
  /** Max chips before ellipsis (matches ClipboardPage file chip preview). */
  previewLimit?: number;
  onOpenPath: (path: string) => void;
}

/**
 * File list body matching ClipboardPage <c>item-file-wrap</c> / <c>item-file-chip</c> layout (favorites have paths in summary only).
 */
export function FavoriteFilePathChips(props: FavoriteFilePathChipsProps): JSX.Element | null {
  const { paths, previewLimit = defaultPreviewLimit, onOpenPath } = props;
  if (paths.length === 0) {
    return null;
  }

  const entries = paths.map((path) => ({
    path,
    name: getPathFileName(path) || path
  }));
  const preview = entries.slice(0, previewLimit);
  const hasOverflow = entries.length > preview.length;
  const tooltipFullText = entries.map((e) => e.path).join("\n");

  return (
    <div
      className="item-title primary-text item-file-primary item-file-primary-wrap favorite-card-file-primary"
      title={tooltipFullText}
      onClick={(e) => e.stopPropagation()}
      onDoubleClick={(e) => e.stopPropagation()}
    >
      <div className="item-file-wrap">
        {preview.map((entry) => (
          <div key={entry.path} className="item-file-chip" title={entry.path}>
            <IconControl file={entry.path} size={16} />
            <span className="item-file-chip-name">{entry.name}</span>
            <button
              type="button"
              className="item-file-open-link"
              aria-label={`打开 ${entry.name}`}
              title="在资源管理器或默认应用中打开"
              onClick={(e: MouseEvent<HTMLButtonElement>) => {
                e.stopPropagation();
                onOpenPath(entry.path);
              }}
            >
              打开
            </button>
          </div>
        ))}
        {hasOverflow && (
          <span
            className="item-file-chip item-file-chip-ellipsis"
            title={`还有 ${entries.length - preview.length} 个文件`}
          >
            ...
          </span>
        )}
      </div>
    </div>
  );
}
