import type { ClipContextMenuAction, ClipContextMenuEntry } from "./clipContextMenu";
import type { FaIconGlyph } from "./clipListItemFaIcons";
import {
  faLightBolt,
  faLightBroom,
  faLightClipboard,
  faLightCloud,
  faLightCode,
  faLightEdit,
  faLightFile,
  faLightFolder,
  faLightFolderOpen,
  faLightFolderPlus,
  faLightImage,
  faLightKeyboard,
  faLightLevelUp,
  faLightLink,
  faLightPaste,
  faLightPlus,
  faLightRedo,
  faLightSortAlphaUp,
  faLightStar,
  faLightText,
  faLightThLarge,
  faLightThumbtack,
  faLightTrashAlt
} from "./clipListItemFaIcons";

export type ClipContextMenuBlock =
  | { kind: "tiles"; key: string; items: ClipContextMenuAction[]; compact: boolean }
  | { kind: "row"; item: ClipContextMenuAction }
  | { kind: "separator"; key: string }
  | { kind: "label"; key: string; label: string };

/** Primary actions stay an icon strip; named sections use text-sized, wrapping chips. */
export function clipContextMenuTilesClass(itemCount: number, compact = itemCount <= 3): string {
  if (compact) {
    return "clip-context-menu-tiles clip-context-menu-tiles--inline";
  }
  if (itemCount > 5) {
    return "clip-context-menu-tiles clip-context-menu-tiles--wrap";
  }
  return "clip-context-menu-tiles";
}

const TILE_KEYS = new Set([
  "paste",
  "paste-selection",
  "paste-enter",
  "copy",
  "copy-only",
  "copy-selection",
  "favorite",
  "pin-toggle",
  "delete",
  "delete-selection",
  "remove",
  "edit",
  "rename"
]);

function iconForKey(key: string, label: string): FaIconGlyph | undefined {
  if (key === "pin-toggle" && label.includes("取消") && !label.includes("或")) {
    return faLightLevelUp;
  }
  switch (key) {
    case "paste":
    case "paste-selection":
    case "fifo-paste":
      return faLightPaste;
    case "paste-enter":
      return faLightKeyboard;
    case "paste-plain-text":
      return faLightText;
    case "paste-standard-text":
      return faLightCode;
    case "reverse-paste":
      return faLightSortAlphaUp;
    case "copy":
    case "copy-only":
    case "copy-selection":
      return faLightClipboard;
    case "copy-as-gif":
      return faLightImage;
    case "favorite":
      return faLightStar;
    case "pin-toggle":
    case "pin-snipaste":
    case "pin-pixpin":
      return faLightThumbtack;
    case "delete":
    case "delete-selection":
    case "remove":
      return faLightTrashAlt;
    case "edit":
    case "rename":
      return faLightEdit;
    case "reveal-file":
    case "reveal":
      return faLightFile;
    case "reveal-folder":
      return faLightFolderOpen;
    case "lan-share":
      return faLightCloud;
    case "split-lines":
    case "split-files":
    case "distinct":
      return faLightBroom;
    case "add-text":
    case "add-batch-text":
      return faLightText;
    case "add-favorite-folder":
    case "add-favorite-folder-at-root":
      return faLightFolderPlus;
    case "add-files":
      return faLightFile;
    case "add-dirs":
      return faLightFolder;
    case "add-link":
      return faLightLink;
    case "add-action-hint":
      return faLightBolt;
    case "refresh":
      return faLightRedo;
    case "open-in-panel":
    case "open-panel":
      return faLightThLarge;
    case "scroll-top":
      return faLightLevelUp;
    default:
      if (key.startsWith("clipboard-")) {
        return faLightPaste;
      }
      if (key.startsWith("row-pin")) {
        return faLightThumbtack;
      }
      if (key.startsWith("add-")) {
        return faLightPlus;
      }
      return undefined;
  }
}

export function resolveClipContextMenuLayout(entry: ClipContextMenuAction): "tile" | "row" {
  return entry.layout ?? (TILE_KEYS.has(entry.key) ? "tile" : "row");
}

export function resolveClipContextMenuIcon(entry: ClipContextMenuAction): FaIconGlyph | undefined {
  return entry.icon ?? iconForKey(entry.key, entry.label);
}

export function resolveClipContextMenuTileLabel(entry: ClipContextMenuAction, compact = false): string {
  if (entry.tileLabel) {
    return entry.tileLabel;
  }
  if (compact) {
    return entry.label;
  }
  if (entry.key === "paste" && entry.label.startsWith("按选择")) {
    return "粘贴";
  }
  if (entry.key === "pin-toggle") {
    return entry.label.includes("取消") && !entry.label.includes("或") ? "取消置顶" : "置顶";
  }
  if (entry.key === "lan-share") {
    return "局域网";
  }
  if (entry.key === "paste-plain-text") {
    return "纯文本";
  }
  if (entry.key === "paste-standard-text") {
    return "规范粘贴";
  }
  if (entry.key === "fifo-paste") {
    return "连续粘贴";
  }
  return entry.label;
}

export function layoutClipContextMenu(entries: ClipContextMenuEntry[]): ClipContextMenuBlock[] {
  const blocks: ClipContextMenuBlock[] = [];
  let tiles: ClipContextMenuAction[] = [];
  let namedSection = false;

  const flushTiles = (): void => {
    if (tiles.length === 0) {
      return;
    }
    if (tiles.length === 1) {
      blocks.push({ kind: "row", item: tiles[0] });
    } else {
      blocks.push({
        kind: "tiles",
        key: `tiles-${tiles[0].key}`,
        items: tiles,
        compact: namedSection || tiles.length <= 3
      });
    }
    tiles = [];
  };

  for (const entry of entries) {
    if (entry.kind === "separator") {
      flushTiles();
      blocks.push(entry);
      namedSection = false;
      continue;
    }
    if (entry.kind === "label") {
      flushTiles();
      blocks.push(entry);
      namedSection = true;
      continue;
    }
    if (resolveClipContextMenuLayout(entry) === "tile") {
      tiles.push(entry);
      continue;
    }
    flushTiles();
    blocks.push({ kind: "row", item: entry });
  }
  flushTiles();
  return blocks;
}

export function estimateLaidOutMenuSize(entries: ClipContextMenuEntry[]): { width: number; height: number } {
  const blocks = layoutClipContextMenu(entries);
  let width = 312;
  for (const block of blocks) {
    if (block.kind === "row") {
      width = Math.max(width, Math.min(420, [...block.item.label].length * 12 + 58));
    }
  }
  const contentWidth = width - 12;
  let height = 12 + Math.max(0, blocks.length - 1);
  for (const block of blocks) {
    if (block.kind === "separator") {
      height += 7;
      continue;
    }
    if (block.kind === "label") {
      height += 19;
      continue;
    }
    if (block.kind === "tiles") {
      if (block.compact) {
        let rows = 1;
        let usedWidth = 0;
        for (const item of block.items) {
          const chipWidth = Math.min(contentWidth, [...resolveClipContextMenuTileLabel(item, true)].length * 12 + 37);
          if (usedWidth > 0 && usedWidth + 4 + chipWidth > contentWidth) {
            rows += 1;
            usedWidth = 0;
          }
          usedWidth += (usedWidth > 0 ? 4 : 0) + chipWidth;
        }
        height += rows * 26 + (rows - 1) * 4 + 2;
      } else {
        const cols = block.items.length > 5 ? 3 : block.items.length;
        height += Math.ceil(block.items.length / cols) * 46 + 2;
      }
      continue;
    }
    height += Math.max(1, Math.ceil([...block.item.label].length * 12 / (contentWidth - 40))) * 18 + 8;
  }
  return { width, height: Math.max(72, height) };
}
