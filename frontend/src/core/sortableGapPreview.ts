/** Shared insert-index math for drag-to-reorder drop targets. */

export function resolveSortableInsertBeforeId(
  orderedIds: string[],
  targetId: string,
  zone: "before" | "after"
): string | null {
  if (zone === "before") {
    return targetId;
  }

  const targetIndex = orderedIds.indexOf(targetId);
  if (targetIndex < 0) {
    return null;
  }

  return targetIndex + 1 < orderedIds.length ? orderedIds[targetIndex + 1] : null;
}

export function resolveVerticalDropZone(rowRect: DOMRect, clientY: number): "before" | "after" {
  const height = Math.max(rowRect.height, 1);
  return clientY - rowRect.top < height / 2 ? "before" : "after";
}

/** Insert a contiguous block of ids before/after a target while preserving block order. */
export function computeBatchReorderIds(
  orderedIds: string[],
  sourceIds: string[],
  targetId: string,
  zone: "before" | "after"
): string[] | null {
  const sourceSet = new Set(sourceIds);
  if (sourceSet.size === 0 || sourceSet.has(targetId)) {
    return null;
  }

  const moving = orderedIds.filter((id) => sourceSet.has(id));
  if (moving.length === 0) {
    return null;
  }

  const remaining = orderedIds.filter((id) => !sourceSet.has(id));
  let insertIndex = remaining.indexOf(targetId);
  if (insertIndex < 0) {
    return null;
  }
  if (zone === "after") {
    insertIndex += 1;
  }

  return [...remaining.slice(0, insertIndex), ...moving, ...remaining.slice(insertIndex)];
}

export function resolvePanelDragSourceIds(
  pageItems: { id: string }[],
  pointerItemId: string,
  selectedIds: string[]
): string[] {
  if (selectedIds.includes(pointerItemId) && selectedIds.length > 1) {
    const selected = new Set(selectedIds);
    return pageItems.filter((item) => selected.has(item.id)).map((item) => item.id);
  }

  return [pointerItemId];
}
