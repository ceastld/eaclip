import type { ClipItemDto, FavorItemDto } from "./apiClient";

/**
 * Frontend SourceCache for clipboard / favorites list rows.
 * Host remains source of truth; FE joins search hits (ids + match) against this map.
 */

const clipById = new Map<string, ClipItemDto>();
const favorById = new Map<string, FavorItemDto>();

export function upsertClipSourceItems(items: readonly ClipItemDto[]): void {
  for (const item of items) {
    if (!item?.id) {
      continue;
    }
    clipById.set(item.id, item);
  }
}

export function removeClipSourceIds(ids: readonly string[]): void {
  for (const id of ids) {
    clipById.delete(id);
  }
}

export function getClipSourceItem(id: string): ClipItemDto | undefined {
  return clipById.get(id);
}

export function clearClipSourceCache(): void {
  clipById.clear();
}

export function upsertFavorSourceItems(items: readonly FavorItemDto[]): void {
  for (const item of items) {
    if (!item?.id) {
      continue;
    }
    favorById.set(item.id, item);
  }
}

export function removeFavorSourceIds(ids: readonly string[]): void {
  for (const id of ids) {
    favorById.delete(id);
  }
}

export function getFavorSourceItem(id: string): FavorItemDto | undefined {
  return favorById.get(id);
}

export function clearFavorSourceCache(): void {
  favorById.clear();
}

/** Join ordered hits with cache; returns missing ids that need hydration. */
export function joinClipHits(
  hits: ReadonlyArray<{ id: string; highlightedText?: string | null; highlightHitRanges?: ClipItemDto["highlightHitRanges"] }>
): { items: ClipItemDto[]; missingIds: string[] } {
  const items: ClipItemDto[] = [];
  const missingIds: string[] = [];
  for (const hit of hits) {
    const cached = clipById.get(hit.id);
    if (!cached) {
      missingIds.push(hit.id);
      continue;
    }
    // id-only hits (no query): clear prior search decorations so stale ranges do not stick.
    const hasMatchPayload = hit.highlightedText != null || hit.highlightHitRanges != null;
    if (!hasMatchPayload) {
      items.push({
        ...cached,
        highlightedText: cached.displayText || cached.highlightedText || "",
        highlightHitRanges: []
      });
      continue;
    }
    items.push({
      ...cached,
      highlightedText: hit.highlightedText ?? cached.displayText ?? cached.highlightedText ?? "",
      // Prefer hit ranges (including empty) over cached ranges from a previous query.
      highlightHitRanges: hit.highlightHitRanges ?? []
    });
  }
  return { items, missingIds };
}

export async function materializeClipListFromResponse(
  page: {
    items?: ClipItemDto[] | null;
    hits?: ReadonlyArray<{
      id: string;
      highlightedText?: string | null;
      highlightHitRanges?: ClipItemDto["highlightHitRanges"];
    }> | null;
  },
  fetchByIds: (ids: string[]) => Promise<ClipItemDto[]>,
  isCurrent: () => boolean = () => true
): Promise<ClipItemDto[]> {
  if (!isCurrent()) {
    return [];
  }
  if (page.items?.length) {
    upsertClipSourceItems(page.items);
  }

  const hits =
    page.hits && page.hits.length > 0
      ? page.hits
      : (page.items ?? []).map((item) => ({
          id: item.id,
          highlightedText: item.highlightedText,
          highlightHitRanges: item.highlightHitRanges
        }));

  if (hits.length === 0) {
    return [];
  }

  let { items, missingIds } = joinClipHits(hits);
  if (missingIds.length > 0) {
    const fetched = await fetchByIds(missingIds);
    // A newer delta/list request may have filled this shared cache while the
    // detail GET was pending. Do not overwrite it before the caller checks.
    if (!isCurrent()) {
      return [];
    }
    upsertClipSourceItems(fetched);
    ({ items } = joinClipHits(hits));
  }
  // Persist joined highlight fields so later warm-cache / delta paths keep marks.
  if (!isCurrent()) {
    return [];
  }
  upsertClipSourceItems(items);
  return items;
}

export function joinFavorHits(hits: ReadonlyArray<{ id: string }>): {
  items: FavorItemDto[];
  missingIds: string[];
} {
  const items: FavorItemDto[] = [];
  const missingIds: string[] = [];
  for (const hit of hits) {
    const cached = favorById.get(hit.id);
    if (!cached) {
      missingIds.push(hit.id);
      continue;
    }
    items.push(cached);
  }
  return { items, missingIds };
}

export async function materializeFavorListFromResponse(
  page: {
    items?: FavorItemDto[] | null;
    hits?: ReadonlyArray<{ id: string }> | null;
  },
  fetchByIds: (ids: string[]) => Promise<FavorItemDto[]>
): Promise<FavorItemDto[]> {
  if (page.items?.length) {
    upsertFavorSourceItems(page.items);
  }

  const hits =
    page.hits && page.hits.length > 0
      ? page.hits
      : (page.items ?? []).map((item) => ({ id: item.id }));

  if (hits.length === 0) {
    return [];
  }

  let { items, missingIds } = joinFavorHits(hits);
  if (missingIds.length > 0) {
    const fetched = await fetchByIds(missingIds);
    upsertFavorSourceItems(fetched);
    ({ items } = joinFavorHits(hits));
  }
  return items;
}
