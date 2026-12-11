import type { FavorItemDto } from "../core/apiClient";
import { displayFavoriteTitle } from "./favoritesItemUtils";

export type FavoriteFolderDeleteStats = {
  directItems: number;
  directFolders: number;
  descendantItems: number;
  descendantFolders: number;
};

export function favoriteItemNeedsDeleteConfirm(item: FavorItemDto): boolean {
  return item.isFolder && (item.childrenCount ?? 0) > 0;
}

/** Counts all descendants of a favor folder using flat tree `items` keyed by id. */
export function computeFavoriteFolderDeleteStats(
  folderId: string,
  items: Record<string, FavorItemDto>
): FavoriteFolderDeleteStats {
  let directItems = 0;
  let directFolders = 0;
  let descendantItems = 0;
  let descendantFolders = 0;

  function walk(parentId: string, depth: number): void {
    for (const row of Object.values(items)) {
      if (row.parentId !== parentId) {
        continue;
      }

      if (row.isFolder) {
        if (depth === 0) {
          directFolders += 1;
        }
        descendantFolders += 1;
        walk(row.id, depth + 1);
      } else {
        if (depth === 0) {
          directItems += 1;
        }
        descendantItems += 1;
      }
    }
  }

  walk(folderId, 0);
  return { directItems, directFolders, descendantItems, descendantFolders };
}

export function buildFavoriteFolderDeleteMessage(
  folderTitle: string,
  stats: FavoriteFolderDeleteStats
): { title: string; lines: string[] } {
  const title = `删除收藏夹「${folderTitle}」？`;
  const lines: string[] = [];

  const directParts: string[] = [];
  if (stats.directFolders > 0) {
    directParts.push(`${stats.directFolders} 个子收藏夹`);
  }
  if (stats.directItems > 0) {
    directParts.push(`${stats.directItems} 个收藏项`);
  }
  if (directParts.length > 0) {
    lines.push(`直接包含：${directParts.join("、")}`);
  }

  const nestedFolders = stats.descendantFolders - stats.directFolders;
  const nestedItems = stats.descendantItems - stats.directItems;
  const nestedParts: string[] = [];
  if (nestedFolders > 0) {
    nestedParts.push(`${nestedFolders} 个子收藏夹`);
  }
  if (nestedItems > 0) {
    nestedParts.push(`${nestedItems} 个收藏项`);
  }
  if (nestedParts.length > 0) {
    lines.push(`嵌套内容：${nestedParts.join("、")}`);
  }

  const totalNodes = 1 + stats.descendantItems + stats.descendantFolders;
  lines.push(`将删除共 ${totalNodes} 项（含本收藏夹及其全部内容），且无法撤销。`);

  return { title, lines };
}

export function buildFavoriteFolderDeleteMessageFromItem(
  item: FavorItemDto,
  items: Record<string, FavorItemDto>
): { title: string; lines: string[] } {
  const stats = computeFavoriteFolderDeleteStats(item.id, items);
  return buildFavoriteFolderDeleteMessage(displayFavoriteTitle(item), stats);
}
