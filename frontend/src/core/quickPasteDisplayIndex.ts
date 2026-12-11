import type { ClipItemDto } from "./apiClient";

export type QuickPasteDisplayIndex = {
  displayNumber: number;
  isPinned: boolean;
};

function countPinned(items: readonly ClipItemDto[]): number {
  return items.reduce((count, item) => count + (item.isTop ? 1 : 0), 0);
}

/** 1-based badge: non-pinned from top; pinned restart at 1 counting backward from list tail. */
export function getQuickPasteDisplayIndex(
  items: readonly ClipItemDto[],
  listIndex: number
): QuickPasteDisplayIndex {
  const item = items[listIndex];
  if (!item) {
    return { displayNumber: listIndex + 1, isPinned: false };
  }

  if (!item.isTop) {
    let nonPinnedRank = 0;
    for (let i = 0; i <= listIndex; i++) {
      if (!items[i]?.isTop) {
        nonPinnedRank++;
      }
    }

    return { displayNumber: nonPinnedRank, isPinned: false };
  }

  const pinnedCount = countPinned(items);
  let pinnedPosition = 0;
  for (let i = 0; i < listIndex; i++) {
    if (items[i]?.isTop) {
      pinnedPosition++;
    }
  }

  return { displayNumber: pinnedCount - pinnedPosition, isPinned: true };
}

/** Wrap selection at list bounds (matches ClipHostQuickPasteService.MoveSelection). */
export function stepQuickPasteActiveIndex(
  activeIndex: number,
  delta: number,
  totalCount: number
): number {
  if (totalCount <= 0) {
    return 0;
  }

  const max = totalCount - 1;
  if (delta < 0) {
    return activeIndex > 0 ? activeIndex - 1 : max;
  }

  return activeIndex < max ? activeIndex + 1 : 0;
}
