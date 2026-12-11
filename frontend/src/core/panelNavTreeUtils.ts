import type { PanelNavEntryDto } from "./apiClient";

/** Backend root reorder folder id (`ClipHostPanelAppService`). */
export const PANEL_NAV_ROOT_FOLDER_ID = "root";

export function collectExpandableFolderIds(entries: PanelNavEntryDto[]): Set<string> {
  const ids = new Set<string>();
  const walk = (list: PanelNavEntryDto[]): void => {
    for (const entry of list) {
      const children = entry.children ?? [];
      if (children.length > 0) {
        ids.add(entry.favorItemId);
        walk(children);
      }
    }
  };
  walk(entries);
  return ids;
}

/** Folder ids that must be expanded to reveal <paramref name="targetFolderId"/>. */
export function ancestorFolderIdsForNavTarget(
  entries: PanelNavEntryDto[],
  targetFolderId: string
): string[] {
  const walk = (list: PanelNavEntryDto[], path: string[]): string[] | null => {
    for (const entry of list) {
      if (entry.favorItemId === targetFolderId) {
        return path;
      }
      const children = entry.children ?? [];
      if (children.length > 0) {
        const found = walk(children, [...path, entry.favorItemId]);
        if (found) {
          return found;
        }
      }
    }
    return null;
  };
  return walk(entries, []) ?? [];
}

/** All favorite-folder ids shown in the panel nav tree (including nested folders). */
export function collectNavFolderIds(entries: PanelNavEntryDto[], extraIds: string[] = []): Set<string> {
  const ids = new Set<string>(extraIds);
  const walk = (list: PanelNavEntryDto[]): void => {
    for (const entry of list) {
      ids.add(entry.favorItemId);
      walk(entry.children ?? []);
    }
  };
  walk(entries);
  return ids;
}

/** True when <paramref name="candidateId"/> is inside the subtree rooted at <paramref name="ancestorId"/>. */
export function isNavTreeDescendant(
  entries: PanelNavEntryDto[],
  ancestorId: string,
  candidateId: string
): boolean {
  if (ancestorId === candidateId) {
    return true;
  }

  const subtree = findNavSubtree(entries, ancestorId);
  if (!subtree) {
    return false;
  }

  const walk = (entry: PanelNavEntryDto): boolean => {
    if (entry.favorItemId === candidateId) {
      return true;
    }
    return (entry.children ?? []).some(walk);
  };

  return (subtree.children ?? []).some(walk);
}

export function findNavEntryById(entries: PanelNavEntryDto[], folderId: string): PanelNavEntryDto | null {
  return findNavSubtree(entries, folderId);
}

function findNavSubtree(entries: PanelNavEntryDto[], folderId: string): PanelNavEntryDto | null {
  for (const entry of entries) {
    if (entry.favorItemId === folderId) {
      return entry;
    }
    const found = findNavSubtree(entry.children ?? [], folderId);
    if (found) {
      return found;
    }
  }
  return null;
}
