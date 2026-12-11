import type { ClipItemDto } from "./apiClient";

/**
 * Custom HTML5 DataTransfer payload for clip list rows (used when native OLE drag is unavailable).
 * In ClipHost WebView2, {@link tryBeginOleDragFromClipHost} wins and cancels HTML5 drag — this MIME is not set in that case.
 */
export const CLIP_LIST_ITEM_DRAG_JSON_MIME = "application/vnd.intellitools.clip-items+json";

export type ClipListItemDragPayloadV1 = {
  v: 1;
  ids: string[];
  primary: { id: string; kind: string; title: string };
};

export function buildClipListItemDragPayload(item: ClipItemDto, ids: string[]): ClipListItemDragPayloadV1 {
  return {
    v: 1,
    ids,
    primary: {
      id: item.id,
      kind: item.kind,
      title: (item.title || item.summary || "").trim()
    }
  };
}

function primaryPlainTextLine(item: ClipItemDto): string {
  return (item.displayText || item.title || item.summary || "").replace(/\s+/g, " ").trim();
}

/**
 * Populates {@link DataTransfer} for HTML5 drag fallback (dev browser / hosts without OLE bridge).
 */
export function applyClipListItemHtml5DragData(dataTransfer: DataTransfer, item: ClipItemDto, ids: string[]): void {
  dataTransfer.effectAllowed = "copy";
  const primaryText = primaryPlainTextLine(item);
  try {
    dataTransfer.setData("text/plain", ids.length > 1 ? `${ids.length} clip items` : primaryText || item.id);
  } catch {
    // Restricted drag contexts (e.g. some embedded WebViews).
  }
  try {
    dataTransfer.setData(CLIP_LIST_ITEM_DRAG_JSON_MIME, JSON.stringify(buildClipListItemDragPayload(item, ids)));
  } catch {
    // Same restricted contexts as text/plain.
  }
}

/** Returns clip ids from custom MIME if present; otherwise null. */
export function tryParseClipListItemDragIds(dataTransfer: DataTransfer): string[] | null {
  let raw: string;
  try {
    raw = dataTransfer.getData(CLIP_LIST_ITEM_DRAG_JSON_MIME);
  } catch {
    return null;
  }
  if (!raw) {
    return null;
  }
  try {
    const parsed = JSON.parse(raw) as unknown;
    if (!parsed || typeof parsed !== "object") {
      return null;
    }
    const v = (parsed as { v?: unknown }).v;
    const ids = (parsed as { ids?: unknown }).ids;
    if (v !== 1 || !Array.isArray(ids) || ids.some((x) => typeof x !== "string")) {
      return null;
    }
    return ids as string[];
  } catch {
    return null;
  }
}
