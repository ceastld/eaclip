import type { ClipFilterItemDto, ClipItemDto, FavorItemDto } from "./apiClient";

/**
 * Session-scoped in-memory list snapshots for clipboard / favorites primary tabs.
 * Survives KeepAlive unmount (e.g. settings) so remount can paint instantly;
 * tab switches under KeepAlive keep React state and do not need this path.
 */

export type ClipboardAdvancedFilterCache = {
  sortType: number;
  usageFilter: number;
  createTimeFilter: number;
  createTimeFilterStart: string;
  createTimeFilterEnd: string;
  createTimeFilterDate: string;
};

export type ClipboardListCacheSnapshot = {
  items: ClipItemDto[];
  total: number;
  hasMore: boolean;
  query: string;
  category: string;
  advancedFilter: ClipboardAdvancedFilterCache;
  filterItems: ClipFilterItemDto[];
  itemsSignature: string;
  activeCustomProcessFilterId: string | null;
  selectedIds: string[];
  activeIndex: number;
  anchorIndex: number;
};

export type FavoritesListCacheSnapshot = {
  items: FavorItemDto[];
  total: number;
  hasMore: boolean;
  query: string;
  category: string;
  sortBy: "updated" | "title";
};

let clipboardListCache: ClipboardListCacheSnapshot | null = null;
let favoritesListCache: FavoritesListCacheSnapshot | null = null;

export function readClipboardListCache(): ClipboardListCacheSnapshot | null {
  return clipboardListCache;
}

export function writeClipboardListCache(snapshot: ClipboardListCacheSnapshot): void {
  clipboardListCache = snapshot;
}

export function clearClipboardListCache(): void {
  clipboardListCache = null;
}

export function readFavoritesListCache(): FavoritesListCacheSnapshot | null {
  return favoritesListCache;
}

export function writeFavoritesListCache(snapshot: FavoritesListCacheSnapshot): void {
  favoritesListCache = snapshot;
}

export function clearFavoritesListCache(): void {
  favoritesListCache = null;
}
