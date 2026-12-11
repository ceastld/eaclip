import { useCallback, useRef, useState } from "react";
import { clipApi } from "../core/apiClient";
import type { FavorItemDto } from "../core/apiClient";
import { FavoriteDeleteConfirmDialog } from "./FavoriteDeleteConfirmDialog";
import { displayFavoriteTitle } from "./favoritesItemUtils";
import {
  computeFavoriteFolderDeleteStats,
  favoriteItemNeedsDeleteConfirm,
  type FavoriteFolderDeleteStats
} from "./favoritesDeleteUtils";

type PendingConfirm = {
  folderTitle: string;
  stats: FavoriteFolderDeleteStats;
};

export function useFavoriteDeleteConfirm(): {
  confirmFolderDelete: (item: FavorItemDto, treeItems?: Record<string, FavorItemDto>) => Promise<boolean>;
  confirmFolderDeleteById: (
    folderId: string,
    folderTitle: string,
    treeItems?: Record<string, FavorItemDto>
  ) => Promise<boolean>;
  deleteConfirmDialog: JSX.Element | null;
} {
  const [pending, setPending] = useState<PendingConfirm | null>(null);
  const resolverRef = useRef<((confirmed: boolean) => void) | null>(null);

  const finish = useCallback((confirmed: boolean) => {
    resolverRef.current?.(confirmed);
    resolverRef.current = null;
    setPending(null);
  }, []);

  const openConfirm = useCallback(
    (folderTitle: string, stats: FavoriteFolderDeleteStats): Promise<boolean> =>
      new Promise<boolean>((resolve) => {
        resolverRef.current = resolve;
        setPending({ folderTitle, stats });
      }),
    []
  );

  const confirmFolderDelete = useCallback(
    async (item: FavorItemDto, treeItems?: Record<string, FavorItemDto>): Promise<boolean> => {
      if (!favoriteItemNeedsDeleteConfirm(item)) {
        return true;
      }

      const items = treeItems ?? (await clipApi.getFavoriteTree()).items;
      const row = items[item.id] ?? item;
      const stats = computeFavoriteFolderDeleteStats(item.id, items);
      return openConfirm(displayFavoriteTitle(row), stats);
    },
    [openConfirm]
  );

  const confirmFolderDeleteById = useCallback(
    async (
      folderId: string,
      folderTitle: string,
      treeItems?: Record<string, FavorItemDto>
    ): Promise<boolean> => {
      const items = treeItems ?? (await clipApi.getFavoriteTree()).items;
      const row = items[folderId];
      if (!row || !favoriteItemNeedsDeleteConfirm(row)) {
        return true;
      }

      const stats = computeFavoriteFolderDeleteStats(folderId, items);
      return openConfirm(folderTitle.trim() || displayFavoriteTitle(row), stats);
    },
    [openConfirm]
  );

  const deleteConfirmDialog =
    pending != null ? (
      <FavoriteDeleteConfirmDialog
        folderTitle={pending.folderTitle}
        stats={pending.stats}
        onConfirm={() => finish(true)}
        onCancel={() => finish(false)}
      />
    ) : null;

  return { confirmFolderDelete, confirmFolderDeleteById, deleteConfirmDialog };
}
