import type { FavorFolderOptionDto, PanelNavEntryDto } from "./apiClient";
import { findNavEntryById } from "./panelNavTreeUtils";

/** Synthetic id for panel home / uncategorized (collect parentId ""). */
export const FAVOR_FOLDER_PICKER_HOME_ID = "";

export type FavorFolderPickerRow = {
  id: string;
  title: string;
  depth: number;
  pathLabel?: string;
  hasChildren?: boolean;
  /** True for pinned home / uncategorized row. */
  isHome?: boolean;
};

export type FlattenPanelNavPickerOptions = {
  /** Prepend a home/all row (depth 0). */
  includeHome?: boolean;
  homeTitle?: string;
  /** Defaults to FAVOR_FOLDER_PICKER_HOME_ID. */
  homeId?: string;
  /** Depth of the first nav level (0 when home is included as depth 0). */
  startDepth?: number;
};

/** Depth-first flatten of panel nav tree for FavorFolderPickerPopup. */
export function flattenPanelNavToPickerRows(
  navEntries: PanelNavEntryDto[],
  options?: FlattenPanelNavPickerOptions
): FavorFolderPickerRow[] {
  const rows: FavorFolderPickerRow[] = [];
  const includeHome = options?.includeHome === true;
  const homeId = options?.homeId ?? FAVOR_FOLDER_PICKER_HOME_ID;
  const homeTitle = options?.homeTitle?.trim() || "全部";
  const startDepth = options?.startDepth ?? (includeHome ? 1 : 0);

  if (includeHome) {
    rows.push({
      id: homeId,
      title: homeTitle,
      depth: 0,
      hasChildren: navEntries.length > 0,
      isHome: true
    });
  }

  const walk = (list: PanelNavEntryDto[], depth: number, ancestors: string[]): void => {
    for (const entry of list) {
      const title = entry.title || entry.favorItemId;
      const children = entry.children ?? [];
      const pathLabel = ancestors.length > 0 ? [...ancestors, title].join(" / ") : undefined;
      rows.push({
        id: entry.favorItemId,
        title,
        depth,
        pathLabel,
        hasChildren: children.length > 0
      });
      walk(children, depth + 1, [...ancestors, title]);
    }
  };

  walk(navEntries, startDepth, []);
  return rows;
}

/**
 * Multi-root: owning panel root id for a folder (or the id itself when it is a root).
 * Single-root: returns the matching top-level nav entry id when found.
 */
export function resolvePanelRootForFolder(
  navEntries: PanelNavEntryDto[],
  folderId: string
): string | null {
  if (!folderId) {
    return null;
  }
  for (const root of navEntries) {
    if (root.favorItemId === folderId) {
      return root.favorItemId;
    }
    if (findNavEntryById(root.children ?? [], folderId)) {
      return root.favorItemId;
    }
  }
  return null;
}

/** Selected picker value for the current panel selection. */
export function resolvePickerSelectionId(params: {
  isMultiRoot: boolean;
  activeFolderId: string | null;
  panelFavorId: string;
}): string {
  const { isMultiRoot, activeFolderId, panelFavorId } = params;
  if (isMultiRoot) {
    return activeFolderId ?? panelFavorId ?? FAVOR_FOLDER_PICKER_HOME_ID;
  }
  return activeFolderId ?? FAVOR_FOLDER_PICKER_HOME_ID;
}

export type FolderChoicesPickerOptions = {
  includeUncategorized?: boolean;
  uncategorizedTitle?: string;
};

/** Map collect-draft folderChoices (tree-ordered) into picker rows. */
export function folderChoicesToPickerRows(
  choices: readonly FavorFolderOptionDto[],
  options?: FolderChoicesPickerOptions
): FavorFolderPickerRow[] {
  const rows: FavorFolderPickerRow[] = [];
  if (options?.includeUncategorized !== false) {
    rows.push({
      id: FAVOR_FOLDER_PICKER_HOME_ID,
      title: options?.uncategorizedTitle ?? "未分类（默认）",
      depth: 0,
      isHome: true
    });
  }

  for (const folder of choices) {
    const title = folder.title || folder.id;
    rows.push({
      id: folder.id,
      title,
      depth: folder.depth ?? 0,
      pathLabel: folder.pathLabel,
      hasChildren: false
    });
  }
  return rows;
}
