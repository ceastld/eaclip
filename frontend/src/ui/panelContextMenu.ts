import type { FavorClipboardPasteOptionDto, PanelItemDto } from "../core/apiClient";
import type { ClipContextMenuEntry } from "./clipContextMenu";
import {
  buildFavoriteContextMenuEntries,
  type FavoriteContextMenuActions
} from "./favoritesContextMenu";

export type PanelItemContextMenuActions = Omit<FavoriteContextMenuActions, "onEdit"> & {
  onRename: (item: PanelItemDto) => void;
};

export type PanelNavFolderContextMenuActions = {
  close: () => void;
  onRename: () => void;
  onDelete: () => void;
};

export type PanelNavSidebarContextMenuActions = {
  close: () => void;
  onAddFavoriteFolder: () => void;
  onAddFavoriteFolderAtRoot: () => void;
  /** When set, shows rename for the right-clicked folder row. */
  onRename?: () => void;
  /** When set, shows a remove action for the right-clicked folder row. */
  onRemove?: () => void;
};

/** Context menu for the panel left nav sidebar. */
export function buildPanelNavSidebarContextMenuEntries(
  actions: PanelNavSidebarContextMenuActions
): ClipContextMenuEntry[] {
  const { close, onAddFavoriteFolder, onAddFavoriteFolderAtRoot, onRename, onRemove } = actions;
  const entries: ClipContextMenuEntry[] = [];

  if (onRename) {
    entries.push(
      {
        kind: "action",
        key: "rename",
        label: "编辑",
        onClick: () => {
          close();
          onRename();
        }
      },
      { kind: "separator", key: "sep-rename" }
    );
  }

  entries.push(
    {
      kind: "action",
      key: "add-favorite-folder",
      label: "添加收藏夹",
      layout: "tile",
      tileLabel: "收藏夹",
      onClick: () => {
        close();
        onAddFavoriteFolder();
      }
    },
    {
      kind: "action",
      key: "add-favorite-folder-at-root",
      label: "在根节点添加收藏夹",
      layout: "tile",
      tileLabel: "根收藏夹",
      onClick: () => {
        close();
        onAddFavoriteFolderAtRoot();
      }
    }
  );

  if (onRemove) {
    entries.push(
      { kind: "separator", key: "sep-remove" },
      {
        kind: "action",
        key: "remove",
        label: "移除",
        danger: true,
        onClick: () => {
          close();
          onRemove();
        }
      }
    );
  }

  return entries;
}

/** Context menu for a folder row in the panel left nav tree. */
export function buildPanelNavFolderContextMenuEntries(
  actions: PanelNavFolderContextMenuActions
): ClipContextMenuEntry[] {
  const { close, onRename, onDelete } = actions;
  return [
    {
      kind: "action",
      key: "rename",
      label: "编辑",
      onClick: () => {
        close();
        onRename();
      }
    },
    { kind: "separator", key: "sep-nav" },
    {
      kind: "action",
      key: "delete",
      label: "移除",
      danger: true,
      onClick: () => {
        close();
        onDelete();
      }
    }
  ];
}

export type PanelSelectionContextMenuActions = {
  close: () => void;
  onPasteIds: (ids: string[]) => void;
  onCopyIds: (ids: string[]) => void;
  onDeleteIds: (ids: string[]) => void;
};

/** Context menu for one or more panel tiles (multi-select batch actions). */
export function buildPanelSelectionContextMenuEntries(
  ids: string[],
  actions: PanelSelectionContextMenuActions
): ClipContextMenuEntry[] {
  const { close, onPasteIds, onCopyIds, onDeleteIds } = actions;
  const count = ids.length;
  const multi = count > 1;
  const pasteLabel = multi ? `粘贴所选 (${count})` : "粘贴";
  const copyLabel = multi ? `复制所选 (${count})` : "复制";
  const deleteLabel = multi ? `移除所选 (${count})` : "移除";

  return [
    {
      kind: "action",
      key: "paste-selection",
      label: pasteLabel,
      layout: "tile",
      tileLabel: "粘贴",
      onClick: () => {
        close();
        onPasteIds(ids);
      }
    },
    {
      kind: "action",
      key: "copy-selection",
      label: copyLabel,
      layout: "tile",
      tileLabel: "复制",
      onClick: () => {
        close();
        onCopyIds(ids);
      }
    },
    {
      kind: "action",
      key: "delete-selection",
      label: deleteLabel,
      layout: "tile",
      tileLabel: "移除",
      danger: true,
      onClick: () => {
        close();
        onDeleteIds(ids);
      }
    }
  ];
}

export function buildPanelItemContextMenuEntries(
  item: PanelItemDto,
  favorDto: Parameters<typeof buildFavoriteContextMenuEntries>[0],
  actions: PanelItemContextMenuActions
): ClipContextMenuEntry[] {
  const { close, onRename, onPaste, onCopy, onDelete, onOpenShellPath, onRevealShellPath } = actions;

  const head: ClipContextMenuEntry[] = [];

  head.push({
    kind: "action",
    key: "rename",
    label: "编辑",
    onClick: () => {
      close();
      onRename(item);
    }
  });

  if (head.length > 0) {
    head.push({ kind: "separator", key: "sep-head" });
  }

  const tail = buildFavoriteContextMenuEntries(favorDto, {
    close,
    onPaste,
    onCopy,
    onEdit: () => onRename(item),
    onDelete,
    onOpenShellPath,
    onRevealShellPath
  }).filter((entry) => entry.kind === "separator" || entry.key !== "edit");

  return [...head, ...tail];
}

export type PanelShellContextMenuActions = {
  close: () => void;
  onRefresh: () => void;
  clipboardOptions?: FavorClipboardPasteOptionDto[];
  onPasteClipboard: (optionKey: string) => void;
  onAddText: () => void;
  onAddFavoriteFolder: () => void;
  onAddBatchText: () => void;
  onAddLink: () => void;
  onAddFiles: () => void;
  onAddDirectories: () => void;
  onAddActionHint: () => void;
};

export function buildPanelShellContextMenuEntries(
  actions: PanelShellContextMenuActions
): ClipContextMenuEntry[] {
  const {
    close,
    onRefresh,
    clipboardOptions = [],
    onPasteClipboard,
    onAddText,
    onAddFavoriteFolder,
    onAddBatchText,
    onAddLink,
    onAddFiles,
    onAddDirectories,
    onAddActionHint
  } = actions;

  const entries: ClipContextMenuEntry[] = [];

  for (const option of clipboardOptions) {
    entries.push({
      kind: "action",
      key: `clipboard-${option.key}`,
      label: option.label,
      onClick: () => {
        close();
        onPasteClipboard(option.key);
      }
    });
  }

  if (clipboardOptions.length > 0) {
    entries.push({ kind: "separator", key: "sep-clipboard" });
  }

  entries.push(
    { kind: "label", key: "label-add", label: "添加" },
    {
      kind: "action",
      key: "add-text",
      label: "添加文本",
      layout: "tile",
      tileLabel: "文本",
      onClick: () => {
        close();
        onAddText();
      }
    },
    {
      kind: "action",
      key: "add-favorite-folder",
      label: "添加收藏夹",
      layout: "tile",
      tileLabel: "收藏夹",
      onClick: () => {
        close();
        onAddFavoriteFolder();
      }
    },
    {
      kind: "action",
      key: "add-action-hint",
      label: "添加动作",
      layout: "tile",
      tileLabel: "动作",
      onClick: () => {
        close();
        onAddActionHint();
      }
    },
    {
      kind: "action",
      key: "add-link",
      label: "添加当前打开网址",
      layout: "tile",
      tileLabel: "网址",
      onClick: () => {
        close();
        onAddLink();
      }
    },
    {
      kind: "action",
      key: "add-dirs",
      label: "添加文件夹",
      layout: "tile",
      tileLabel: "文件夹",
      onClick: () => {
        close();
        onAddDirectories();
      }
    },
    {
      kind: "action",
      key: "add-files",
      label: "添加文件",
      layout: "tile",
      tileLabel: "文件",
      onClick: () => {
        close();
        onAddFiles();
      }
    },
    {
      kind: "action",
      key: "add-batch-text",
      label: "批量添加文本",
      layout: "tile",
      tileLabel: "批量文本",
      onClick: () => {
        close();
        onAddBatchText();
      }
    },
    { kind: "separator", key: "sep-add" },
    {
      kind: "action",
      key: "refresh",
      label: "刷新",
      onClick: () => {
        close();
        onRefresh();
      }
    }
  );

  return entries;
}
