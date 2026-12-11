export type ClipListAppearanceSlot = "standard" | "simple" | "custom";
export type ClipListItemChrome = "rounded" | "hairline" | "flush";
export type ClipListRowLayout = "standard" | "minimal";
export type ClipListHoverActionKey = "primary" | "edit" | "pin" | "favorite" | "delete";

export type ClipListAppearance = {
  chrome: ClipListItemChrome;
  layout: ClipListRowLayout;
  showProcess: boolean;
  showTime: boolean;
  hoverActions: ClipListHoverActionKey[];
};

export type ClipListCustomAppearanceDto = {
  chrome?: string;
  layout?: string;
  showProcess?: boolean;
  showTime?: boolean;
  hoverActions?: string[];
};

export const CLIP_LIST_HOVER_ACTION_OPTIONS: ReadonlyArray<{
  key: ClipListHoverActionKey;
  label: string;
}> = [
  { key: "primary", label: "复制 / 粘贴" },
  { key: "edit", label: "编辑" },
  { key: "pin", label: "置顶" },
  { key: "favorite", label: "收藏" },
  { key: "delete", label: "删除" }
];

const KNOWN_HOVER = new Set<ClipListHoverActionKey>(
  CLIP_LIST_HOVER_ACTION_OPTIONS.map((item) => item.key)
);

export const CLIP_LIST_APPEARANCE_STANDARD: ClipListAppearance = {
  chrome: "rounded",
  layout: "standard",
  showProcess: true,
  showTime: true,
  hoverActions: ["primary", "edit", "pin", "favorite", "delete"]
};

export const CLIP_LIST_APPEARANCE_SIMPLE: ClipListAppearance = {
  chrome: "hairline",
  layout: "minimal",
  showProcess: false,
  showTime: false,
  hoverActions: ["primary", "pin", "delete"]
};

export const CLIP_LIST_APPEARANCE_CUSTOM_DEFAULT: ClipListAppearance = {
  ...CLIP_LIST_APPEARANCE_SIMPLE
};

export function normalizeClipListAppearanceSlot(raw: string | undefined | null): ClipListAppearanceSlot {
  const v = (raw ?? "").toLowerCase().trim();
  if (v === "simple" || v === "minimal") {
    return "simple";
  }
  if (v === "custom") {
    return "custom";
  }
  return "standard";
}

export function normalizeClipListItemChrome(raw: string | undefined | null): ClipListItemChrome {
  const v = (raw ?? "").toLowerCase().trim();
  if (v === "hairline") {
    return "hairline";
  }
  if (v === "flush") {
    return "flush";
  }
  return "rounded";
}

export function normalizeClipListRowLayout(raw: string | undefined | null): ClipListRowLayout {
  const v = (raw ?? "").toLowerCase().trim();
  return v === "minimal" ? "minimal" : "standard";
}

export function normalizeClipListHoverActions(raw: readonly string[] | undefined | null): ClipListHoverActionKey[] {
  if (raw == null) {
    return [...CLIP_LIST_APPEARANCE_SIMPLE.hoverActions];
  }
  const seen = new Set<ClipListHoverActionKey>();
  const ordered: ClipListHoverActionKey[] = [];
  for (const item of raw) {
    const key = item.trim().toLowerCase() as ClipListHoverActionKey;
    if (!KNOWN_HOVER.has(key) || seen.has(key)) {
      continue;
    }
    seen.add(key);
    ordered.push(key);
  }
  return ordered;
}

export function normalizeClipListCustomAppearance(
  raw: ClipListCustomAppearanceDto | undefined | null
): ClipListAppearance {
  if (raw == null) {
    return { ...CLIP_LIST_APPEARANCE_CUSTOM_DEFAULT };
  }
  return {
    chrome: normalizeClipListItemChrome(raw.chrome),
    layout: normalizeClipListRowLayout(raw.layout),
    showProcess: raw.showProcess === true,
    showTime: raw.showTime === true,
    hoverActions: normalizeClipListHoverActions(raw.hoverActions)
  };
}

export function resolveClipListAppearance(
  slot: ClipListAppearanceSlot,
  custom: ClipListAppearance
): ClipListAppearance {
  if (slot === "simple") {
    return CLIP_LIST_APPEARANCE_SIMPLE;
  }
  if (slot === "custom") {
    return custom;
  }
  return CLIP_LIST_APPEARANCE_STANDARD;
}

/** Map legacy displayMode when the slot field is absent. */
export function appearanceSlotFromLegacyDisplayMode(
  slot: string | undefined | null,
  displayMode: string | undefined | null
): ClipListAppearanceSlot {
  if (slot != null && slot.trim() !== "") {
    return normalizeClipListAppearanceSlot(slot);
  }
  return normalizeClipListRowLayout(displayMode) === "minimal" ? "simple" : "standard";
}
