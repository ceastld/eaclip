import type { ClipFilterItemDto } from "./apiClient";

export const CEA_CLIP_FILTER_TABS_CHANGED = "cea-clip-filter-tabs-changed";

export const CLIP_FILTER_ITEMS_FORM_KEY = "FilterItems";

export type ClipFilterTypeOption = {
  type: string;
  itemType: number;
  label: string;
  defaultName: string;
};

export const CLIP_FILTER_TYPE_OPTIONS: readonly ClipFilterTypeOption[] = [
  { type: "all", itemType: 0x1, label: "全部", defaultName: "默认" },
  { type: "text", itemType: 0x2, label: "所有文本", defaultName: "文本" },
  { type: "plaintext", itemType: 0x20, label: "纯文本", defaultName: "纯文本" },
  { type: "richtext", itemType: 0x40, label: "富文本", defaultName: "富文本" },
  { type: "image", itemType: 0x4, label: "图片", defaultName: "图片" },
  { type: "file", itemType: 0x8, label: "文件", defaultName: "文件" },
  { type: "url", itemType: 0x80, label: "网址", defaultName: "网址" },
  { type: "other", itemType: 0x10, label: "步骤", defaultName: "步骤" }
];

export const DEFAULT_CLIP_FILTER_TABS: ClipFilterItemDto[] = [
  { displayName: "", type: "all", itemType: 0x1, starType: 0 },
  { displayName: "", type: "text", itemType: 0x2, starType: 0 },
  { displayName: "", type: "richtext", itemType: 0x40, starType: 0 },
  { displayName: "", type: "image", itemType: 0x4, starType: 0 },
  { displayName: "", type: "file", itemType: 0x8, starType: 0 },
  { displayName: "", type: "url", itemType: 0x80, starType: 0 }
];

export function dispatchClipFilterTabsChanged(): void {
  window.dispatchEvent(new CustomEvent(CEA_CLIP_FILTER_TABS_CHANGED));
}

export function newClipFilterTabId(): string {
  if (typeof crypto !== "undefined" && "randomUUID" in crypto) {
    return crypto.randomUUID().replace(/-/g, "");
  }
  return `ft_${Date.now()}_${Math.random().toString(36).slice(2, 10)}`;
}

export function resolveClipFilterTypeOption(type: string, itemType: number): ClipFilterTypeOption {
  const key = type.trim().toLowerCase();
  const byType = CLIP_FILTER_TYPE_OPTIONS.find((x) => x.type === key);
  if (byType) {
    return byType;
  }
  const byItem = CLIP_FILTER_TYPE_OPTIONS.find((x) => x.itemType === itemType);
  return byItem ?? CLIP_FILTER_TYPE_OPTIONS[0]!;
}

/** Resolve automatic names only for display; an empty stored name stays empty. */
export function getClipFilterTabDisplayName(tab: ClipFilterItemDto): string {
  return tab.displayName.trim() || resolveClipFilterTypeOption(tab.type, tab.itemType).defaultName;
}

export function changeClipFilterTabType(tab: ClipFilterItemDto, type: string): ClipFilterItemDto {
  const option = resolveClipFilterTypeOption(type, 0);
  return { ...tab, type: option.type, itemType: option.itemType };
}

export function serializeClipFilterTabs(tabs: ClipFilterItemDto[]): string {
  return JSON.stringify(
    tabs.map((tab) => ({
      id: tab.id ?? "",
      displayName: tab.displayName,
      type: tab.type,
      itemType: tab.itemType,
      starType: tab.starType ?? 0
    }))
  );
}

export function parseClipFilterTabs(raw: string | null | undefined): ClipFilterItemDto[] {
  if (!raw || !raw.trim()) {
    return cloneDefaultClipFilterTabs();
  }
  try {
    const data = JSON.parse(raw) as unknown;
    if (!Array.isArray(data)) {
      return cloneDefaultClipFilterTabs();
    }
    const out: ClipFilterItemDto[] = [];
    for (const row of data) {
      if (!row || typeof row !== "object") {
        continue;
      }
      const o = row as Record<string, unknown>;
      const displayName = typeof o.displayName === "string" ? o.displayName : "";
      const type = typeof o.type === "string" ? o.type.trim() : "all";
      const itemType = typeof o.itemType === "number" ? o.itemType : Number(o.itemType ?? 0);
      const starType = typeof o.starType === "number" ? o.starType : Number(o.starType ?? 0);
      const id = typeof o.id === "string" ? o.id.trim() : "";
      if (starType !== 0 || type.toLowerCase() === "star") {
        continue;
      }
      const option = resolveClipFilterTypeOption(type, Number.isFinite(itemType) ? itemType : 0x1);
      out.push({
        id: id || newClipFilterTabId(),
        displayName,
        type: option.type,
        itemType: option.itemType,
        starType: 0
      });
    }
    return out.length > 0 ? out : cloneDefaultClipFilterTabs();
  } catch {
    return cloneDefaultClipFilterTabs();
  }
}

export function cloneDefaultClipFilterTabs(): ClipFilterItemDto[] {
  return DEFAULT_CLIP_FILTER_TABS.map((tab) => ({
    ...tab,
    id: newClipFilterTabId()
  }));
}

export function createClipFilterTab(type = "text"): ClipFilterItemDto {
  const option = resolveClipFilterTypeOption(type, 0);
  return {
    id: newClipFilterTabId(),
    displayName: "",
    type: option.type,
    itemType: option.itemType,
    starType: 0
  };
}
