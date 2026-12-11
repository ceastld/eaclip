import type { FavorItemDto } from "../core/apiClient";

/** Legacy SPA prefix used before API returned created ids (strip from display / edit). */
const favoritesAddMarkerRe = /^\[favorites-add:\d+\]\s*/u;

export function stripInternalFavoriteMarker(text: string): string {
  return text.replace(favoritesAddMarkerRe, "").trimStart();
}

export function displayFavoriteTitle(item: FavorItemDto): string {
  return stripInternalFavoriteMarker((item.title || "").trim());
}

export type FavoriteCategory = "all" | "text" | "image" | "file" | "link" | "folder" | "other";

export const favoriteCategoryOptions: Array<{ key: FavoriteCategory; label: string }> = [
  { key: "all", label: "全部" },
  { key: "text", label: "文本" },
  { key: "image", label: "图片" },
  { key: "file", label: "文件" },
  { key: "link", label: "链接" },
  { key: "folder", label: "收藏夹" },
  { key: "other", label: "其他" }
];

/** Left bleed for full-width tree row highlight (panel edge ← row box). */
export function favoritesTreeRowBleedPx(depth: number): number {
  if (depth <= 0) {
    return 4;
  }
  /* First nested ul: 12 margin + 4 pad; each deeper ul: +8 margin + 4 pad. */
  return 16 + (depth - 1) * 12;
}

export function mapKindToCategory(item: FavorItemDto): FavoriteCategory {
  if (item.isFolder) {
    return "folder";
  }

  const kind = (item.kind || "").toLowerCase();
  if (kind.includes("text") || kind.includes("htmlclip") || kind.includes("qqrichtext")) {
    return "text";
  }
  if (kind.includes("image")) {
    return "image";
  }
  if (kind.includes("file") || kind.includes("directory")) {
    return "file";
  }
  if (kind.includes("link")) {
    return "link";
  }
  return "other";
}

/** File clip summary from BetterClip <c>FileClipItem.GetSummary()</c>: comma-joined absolute paths. */
export function parseFavoriteFileListPathsFromSummary(item: FavorItemDto): string[] {
  if (item.isFolder) {
    return [];
  }
  if (mapKindToCategory(item) !== "file") {
    return [];
  }
  const raw = stripInternalFavoriteMarker((item.summary || "").trim());
  if (!raw) {
    return [];
  }
  if (/^【?\s*文件\s*】?$/u.test(raw)) {
    return [];
  }
  return raw
    .split(",")
    .map((p) => p.trim())
    .filter((p) => p.length > 0);
}

/** Link clip summary from BetterClip <c>LinkClipItem.GetSummary()</c>: title line + URL line. */
export function parseFavoriteLinkUrlFromSummary(item: FavorItemDto): string {
  if (item.isFolder) {
    return "";
  }
  if (mapKindToCategory(item) !== "link") {
    return "";
  }
  const raw = stripInternalFavoriteMarker((item.summary || "").trim());
  if (!raw) {
    return "";
  }
  const httpMatch = raw.match(/https?:\/\/\S+/iu);
  if (httpMatch) {
    return httpMatch[0];
  }
  const lines = raw
    .split(/\r?\n/u)
    .map((line) => line.trim())
    .filter((line) => line.length > 0);
  for (let i = lines.length - 1; i >= 0; i -= 1) {
    const line = lines[i] ?? "";
    if (/^(https?:\/\/|mailto:)/iu.test(line)) {
      return line;
    }
  }
  return "";
}

/** File name segment for path display (matches ClipboardPage list). */
export function getPathFileName(path: string): string {
  const normalized = path.trim();
  if (!normalized) {
    return "";
  }
  const parts = normalized.split(/[\\/]/u);
  return parts[parts.length - 1] || normalized;
}

export function formatFavorTime(value: string): string {
  const ts = Date.parse(value);
  if (!Number.isFinite(ts)) {
    return "";
  }

  const now = Date.now();
  const diff = now - ts;
  const absDiff = Math.abs(diff);
  const minuteMs = 60 * 1000;
  const hourMs = 60 * minuteMs;
  const dayMs = 24 * hourMs;
  const monthMs = 30 * dayMs;

  if (absDiff < 60 * 1000) {
    return "刚刚";
  }
  if (absDiff < hourMs) {
    return `${Math.floor(absDiff / minuteMs)} 分钟前`;
  }
  if (absDiff < dayMs) {
    return `${Math.floor(absDiff / hourMs)} 小时前`;
  }
  if (absDiff < monthMs) {
    return `${Math.floor(absDiff / dayMs)} 天前`;
  }

  const target = new Date(ts);
  const current = new Date(now);
  if (target.getFullYear() === current.getFullYear()) {
    return `${target.getMonth() + 1}月${target.getDate()}日`;
  }

  return `${target.getFullYear()}年${target.getMonth() + 1}月${target.getDate()}日`;
}

export function getMeaningfulSummary(item: FavorItemDto): string {
  const summary = stripInternalFavoriteMarker((item.summary || "").trim());
  if (!summary) {
    return "";
  }

  const normalizedCategory = mapKindToCategory(item);
  const meaninglessPlaceholders = new Set<string>([
    "【收藏夹】",
    "【图片】",
    "【文件】",
    "【文本】",
    "【链接】"
  ]);
  if (meaninglessPlaceholders.has(summary)) {
    return "";
  }

  if (normalizedCategory === "folder" && /^【?\s*收藏夹\s*】?$/u.test(summary)) {
    return "";
  }

  return summary;
}

function itemMatchesQuery(item: FavorItemDto, q: string): boolean {
  const needle = q.trim().toLowerCase();
  if (!needle) {
    return true;
  }
  return (
    (item.title || "").toLowerCase().includes(needle) ||
    (item.summary || "").toLowerCase().includes(needle) ||
    (item.kind || "").toLowerCase().includes(needle)
  );
}

function itemMatchesCategory(item: FavorItemDto, category: FavoriteCategory): boolean {
  if (category === "all") {
    return true;
  }
  return mapKindToCategory(item) === category;
}

/** Sibling order under a parent; roots use `parentId === ""` in API DTOs. */
export function getSortedChildIds(
  parentId: string,
  items: Record<string, FavorItemDto>,
  sortBy: "updated" | "title"
): string[] {
  const rows = Object.values(items).filter((x) => x.parentId === parentId);
  const ids = rows.map((x) => x.id);
  ids.sort((a, b) => {
    const ia = items[a];
    const ib = items[b];
    if (!ia || !ib) {
      return 0;
    }
    if (sortBy === "title") {
      return ia.title.localeCompare(ib.title);
    }
    return Date.parse(ib.updateTime) - Date.parse(ia.updateTime);
  });
  return ids;
}

/**
 * Which nodes should appear when filtering by category + search.
 * Folders stay visible if they have any visible descendant (or match themselves).
 */
export function computeVisibleIds(
  items: Record<string, FavorItemDto>,
  rootIds: string[],
  category: FavoriteCategory,
  query: string,
  sortBy: "updated" | "title"
): Set<string> {
  const visible = new Set<string>();

  function dfs(id: string): boolean {
    const item = items[id];
    if (!item) {
      return false;
    }

    const childIds = getSortedChildIds(id, items, sortBy);
    let anyChildVisible = false;
    for (const cid of childIds) {
      if (dfs(cid)) {
        anyChildVisible = true;
      }
    }

    const selfOk = itemMatchesCategory(item, category) && itemMatchesQuery(item, query);
    const show = item.isFolder ? anyChildVisible || selfOk : selfOk;

    if (show) {
      visible.add(id);
    }
    return show;
  }

  for (const rid of rootIds) {
    dfs(rid);
  }
  return visible;
}

/** Expand folders that are ancestors of any id in `visibleIds`. */
export function ancestorFolderIdsForVisible(
  items: Record<string, FavorItemDto>,
  visibleIds: Set<string>
): Set<string> {
  const expanded = new Set<string>();
  for (const start of visibleIds) {
    let cur = items[start]?.parentId;
    while (cur) {
      const p = items[cur];
      if (p?.isFolder) {
        expanded.add(cur);
      }
      const next = p?.parentId;
      if (!next) {
        break;
      }
      cur = next;
    }
  }
  return expanded;
}
