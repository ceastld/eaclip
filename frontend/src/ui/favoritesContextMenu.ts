import type { FavorItemDto } from "../core/apiClient";
import type { ClipContextMenuEntry } from "./clipContextMenu";
import { mapKindToCategory, parseFavoriteFileListPathsFromSummary } from "./favoritesItemUtils";

function parentDirectoryPath(filePath: string): string {
  const normalized = filePath.trim();
  const idx = Math.max(normalized.lastIndexOf("\\"), normalized.lastIndexOf("/"));
  return idx > 0 ? normalized.slice(0, idx) : normalized;
}

export type FavoriteContextMenuActions = {
  close: () => void;
  onPaste: (item: FavorItemDto) => void;
  onCopy: (item: FavorItemDto) => void;
  onEdit: (item: FavorItemDto) => void;
  onDelete: (item: FavorItemDto) => void;
  onOpenShellPath: (path: string) => void;
  /** Locate file/folder: Save As dialog when present, else Explorer. */
  onRevealShellPath?: (path: string) => void;
  onOpenInPanel?: (item: FavorItemDto) => void;
};

/**
 * Context menu entries for a single favorite (aligned with card/tree actions and clipboard file locate).
 */
export function buildFavoriteContextMenuEntries(
  item: FavorItemDto,
  actions: FavoriteContextMenuActions
): ClipContextMenuEntry[] {
  const { close, onPaste, onCopy, onEdit, onDelete, onOpenShellPath, onRevealShellPath, onOpenInPanel } = actions;
  const revealPath = onRevealShellPath ?? onOpenShellPath;
  const filePaths = parseFavoriteFileListPathsFromSummary(item);
  const firstPath = filePaths[0] ?? "";
  const hasFileLocate = mapKindToCategory(item) === "file" && firstPath.length > 0;

  const entries: ClipContextMenuEntry[] = [];

  if (!item.isFolder) {
    entries.push(
      {
        kind: "action",
        key: "paste",
        label: "粘贴",
        layout: "tile",
        onClick: () => {
          close();
          onPaste(item);
        }
      },
      {
        kind: "action",
        key: "copy",
        label: "复制",
        layout: "tile",
        onClick: () => {
          close();
          onCopy(item);
        }
      }
    );
  }

  entries.push(
    {
      kind: "action",
      key: "edit",
      label: "编辑",
      layout: "tile",
      onClick: () => {
        close();
        onEdit(item);
      }
    },
    {
      kind: "action",
      key: "delete",
      label: "移除",
      layout: "tile",
      danger: true,
      onClick: () => {
        close();
        onDelete(item);
      }
    }
  );

  if (hasFileLocate) {
    entries.push(
      { kind: "separator", key: "sep-file" },
      {
        kind: "action",
        key: "reveal-file",
        label: "定位文件",
        layout: "tile",
        onClick: () => {
          close();
          revealPath(firstPath);
        }
      },
      {
        kind: "action",
        key: "reveal-folder",
        label: "定位文件夹",
        layout: "tile",
        onClick: () => {
          close();
          revealPath(parentDirectoryPath(firstPath));
        }
      }
    );
  }

  if (item.isFolder && onOpenInPanel) {
    entries.push(
      { kind: "separator", key: "sep-panel" },
      {
        kind: "action",
        key: "open-in-panel",
        label: "在超级面板中打开",
        onClick: () => {
          close();
          onOpenInPanel(item);
        }
      }
    );
  }

  return entries;
}
