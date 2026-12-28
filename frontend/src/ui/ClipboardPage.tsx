import { lazy, Suspense, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ComponentType } from "react";
import { useLocation, useSearchParams } from "react-router-dom";
import type { CSSProperties, DragEvent, KeyboardEvent, MouseEvent, SyntheticEvent, UIEvent, WheelEvent } from "react";
import { acquireSharedClipWebSession, clipApi, ensureClipWebSessionId, getClipSessionId, releaseSharedClipWebSession, resetHungClipWebSessionCreate } from "../core/apiClient";
import { isTauriClipHost } from "../core/clipHostEnvironment";
import { ProcessFilterPresetStore, type CustomProcessFilterPreset } from "../core/processFilterPresetStore";
export type { CustomProcessFilterPreset } from "../core/processFilterPresetStore";
import { getClipImageDpiCompensationZoomStyle } from "../core/clipRasterDisplayScale";
import { getExecutionSourceHandle } from "../core/clipHostExecutionContext";
import {
  getClipListItemHoverPrimaryAction
} from "../core/clipListExecuteModeOptions";
import { useClipListSettings } from "../core/useClipListSettings";
import { lanShareApi } from "../core/lanShareApi";
import { ClipBottomToolbar } from "./ClipBottomToolbar";
import { useCategoryTabsOverflowCompact } from "./useCategoryTabsOverflowCompact";
import { devApiPortOverrideChangedEventName } from "../core/localBackendEndpoint";
import { isWithinClipPortalOverlay } from "../core/clipPortalOverlay";
import { getClipKindDisplayLabel, isStepClipKind, isTextLikeClipKind } from "../core/clipKindUi";
import type {
  ClipFileInfoDto,
  ClipFilterItemDto,
  ClipHighlightHitRange,
  ClipItemDto,
  ClipListAdvancedFilterDto,
  ClipPinOverlayProviderApi,
  ClipPinOverlayStatusDto,
  ClipProcessFilterSpecDto,
  ClipSourceProcessOptionDto
} from "../core/apiClient";
import type { ClipRealtimeConnection } from "../core/clipRealtimeClient";
import { createClipRealtimeConnection } from "../core/clipRealtimeClient";
import { WsClient } from "../core/wsClient";
import { IconControl } from "./IconControl";
import { FilterBox } from "./FilterBox";
import { ClipImageHoverPreviewPortal } from "./ClipImageHoverPreviewPortal";
import { postClipboardHostChrome } from "../core/clipboardHostChrome";
import { isClipHostClipboardRoute } from "../core/clipHostPrimaryTabs";
import { subscribeClipHostClearFilters } from "../core/clipHostClearFilters";
import {
  CEA_CLIP_FILTER_TABS_CHANGED,
  CLIP_FILTER_ITEMS_FORM_KEY,
  DEFAULT_CLIP_FILTER_TABS,
  dispatchClipFilterTabsChanged,
  getClipFilterTabDisplayName,
  serializeClipFilterTabs
} from "../core/clipFilterTabs";
import { SettingsFilterTabsEditor } from "./SettingsFilterTabsEditor";
import {
  clearClipboardListCache,
  readClipboardListCache,
  writeClipboardListCache,
  type ClipboardListCacheSnapshot
} from "../core/clipPrimaryTabListCache";
import {
  materializeClipListFromResponse,
  removeClipSourceIds,
  upsertClipSourceItems
} from "../core/clipSourceCache";
import type { ClipChangedEventPayload } from "../core/clipRealtimeClient";
import { useToast } from "./ToastHost";
import { useClipDeferredClear } from "../core/useClipDeferredClear";
import { ClipDeferredClearBanner } from "./ClipDeferredClearBanner";
import { tryBeginOleDragFromClipHost } from "../core/clipboardHostOleDrag";
import { applyClipListItemHtml5DragData } from "../core/clipListItemDragData";
import { isComposingKeyboardEvent, isEditableTextKeyboardTarget } from "../core/editableDom";
import {
  getSingleLinePathCandidateForListItem,
  looksLikeSingleLineProbedLocalPath
} from "../core/localPathProbe";
import { isLocalImageFilePath, isTextLineLocalImagePath } from "../core/localImagePath";
import { ClipListFileChipIcon } from "./ClipListFileChipIcon";
import { ClipListItemHoverActions } from "./ClipListItemHoverActions";
import { renderHighlightedTextWithLinks } from "./clipInlineLinkRender";
import { ClipListItemMinimalRow } from "./ClipListItemMinimalRow";
import { ClipHistoryMarker } from "./ClipHistoryMarker";
import { ClipStepListPreview, hasStepPresentationContent } from "./ClipStepListPreview";
import { flattenListHighlightForClamp } from "./clipListRowDisplay";
import {
  ClipContextMenuOverlay,
  openClipContextMenuAtPoint,
  useClipContextMenuDismiss,
  type ClipContextMenuEntry,
  type ClipContextMenuState
} from "./clipContextMenu";
import {
  FifoPasteQueuePanel,
  type FifoPasteQueuePanelState
} from "./FifoPasteQueuePanel";
import { ClipListLocalImagePreview } from "./ClipListLocalImagePreview";
import { ImRichMixedPreview } from "./ImRichMixedPreview";
import type { FaIconGlyph } from "./clipListItemFaIcons";
import {
  ClipListItemFaIcon,
  faLightThLarge,
  faLightCode,
  faLightListOl,
  faLightLink,
  faLightEdit,
  faLightSearch,
  faLightFilter,
  faLightFolder,
  faLightImage,
  faLightArrowUp,
  faLightPlus,
  faLightSortAlphaDown,
  faLightSortAlphaUp,
  faLightStar,
  faLightText,
  faLightThumbtack,
  faLightTimes,
  faLightTrashAlt
} from "./clipListItemFaIcons";

function lazyWithRetry<T extends { default: ComponentType<any> }>(importer: () => Promise<T>) {
  return lazy(async () => {
    try {
      return await importer();
    } catch {
      await new Promise((resolve) => window.setTimeout(resolve, 250));
      return await importer();
    }
  });
}

const ClipItemEditorDrawer = lazyWithRetry(() =>
  import("./ClipItemEditorDrawer").then((module) => ({ default: module.ClipItemEditorDrawer }))
);
const ClipEditorMain = lazyWithRetry(() =>
  import("./ClipEditorMain").then((module) => ({ default: module.ClipEditorMain }))
);

/** Empty state when inline editor is open but list has no focused row */
const clipInlineEditEmpty = (
  <div className="clip-editor-empty">
    <p className="clip-editor-empty-title">未选择项目</p>
    <p className="clip-editor-empty-desc">在左侧列表中单击一条记录进行编辑。</p>
  </div>
);

type ClipCategory = string;
const fileChipPreviewLimit = 8;

/**
 * Skip hover preview when the list thumbnail already shows the full intrinsic image (hover would not be larger),
 * or when the image fits entirely under the list thumb cap on the long edge.
 */
function shouldSkipClipListImageHoverPreview(thumb: HTMLImageElement, maxListDimensionPx: number): boolean {
  const nw = thumb.naturalWidth;
  const nh = thumb.naturalHeight;
  if (!nw || !nh) {
    return false;
  }
  const tol = 1.5;
  const cw = thumb.clientWidth;
  const ch = thumb.clientHeight;
  if (cw + tol >= nw && ch + tol >= nh) {
    return true;
  }
  return Math.max(nw, nh) <= maxListDimensionPx;
}

type AdvancedFilterState = {
  sortType: number;
  usageFilter: number;
  createTimeFilter: number;
  createTimeFilterStart: string;
  createTimeFilterEnd: string;
  createTimeFilterDate: string;
};

const DEFAULT_ADVANCED_FILTER: AdvancedFilterState = {
  sortType: 0,
  usageFilter: 0,
  createTimeFilter: 0,
  createTimeFilterStart: "",
  createTimeFilterEnd: "",
  createTimeFilterDate: ""
};

function selectionSupportsPinOverlay(items: ClipItemDto[]): boolean {
  return items.some(
    (x) => isTextLikeClipKind(x.kind) || x.kind === "ImageClipItem" || x.kind === "FileClipItem"
  );
}

const defaultFilterItems: ClipFilterItemDto[] = DEFAULT_CLIP_FILTER_TABS;

/** Toolbar category icons: Font Awesome Pro Light paths (aligned with IntelliTools.IconPathData / EFontAwesomeIcon; “默认” uses Light_ThLarge-style 2×2 grid). */
function categoryToolbarGlyph(filter: ClipFilterItemDto): FaIconGlyph {
  if (isPinnedOnlyTabFilter(filter)) {
    return faLightThumbtack;
  }

  if (filter.starType === 1 || filter.type === "star") {
    return faLightStar;
  }

  switch (filter.type) {
    case "plaintext":
      return faLightText;
    case "richtext":
      return faLightCode;
    case "other":
      return faLightListOl;
    case "url":
      return faLightLink;
    default:
      break;
  }

  switch (filter.itemType) {
    case 0x20:
      return faLightText;
    case 0x40:
      return faLightCode;
    case 0x10:
      return faLightListOl;
    case 0x2:
      return faLightText;
    case 0x4:
      return faLightImage;
    case 0x8:
      return faLightFolder;
    case 0x80:
      return faLightLink;
    case 0x1:
    default:
      return faLightThLarge;
  }
}

function getFilterKey(filter: ClipFilterItemDto): string {
  if (filter.id && filter.id.trim().length > 0) {
    return `id:${filter.id}`;
  }
  return `${filter.displayName}_${filter.type}_${filter.itemType}_${filter.starType}`;
}

function isCategoryTabFilter(filter: ClipFilterItemDto): boolean {
  if (isPinnedOnlyTabFilter(filter)) {
    return false;
  }
  if (filter.starType === 1 || filter.type === "star") {
    return false;
  }
  return true;
}

function getBaseType(type: string): string {
  if (type === "default" || type === "star") {
    return "all";
  }
  return type || "all";
}

function buildBaseFilters(filters: ClipFilterItemDto[]): ClipFilterItemDto[] {
  const source = filters.filter(isCategoryTabFilter);
  if (source.length === 0) {
    return defaultFilterItems.filter((x) => isCategoryTabFilter(x));
  }
  const mapped = source.map((x) => ({ ...x, type: getBaseType(x.type), starType: 0 }));
  const unique = new Map<string, ClipFilterItemDto>();
  for (const item of mapped) {
    const key = getFilterKey(item);
    if (!unique.has(key)) {
      unique.set(key, item);
    }
  }
  return Array.from(unique.values());
}

/** Shown when "单独显示置顶项" is checked; list API type "star" = pinned (IsTop) items only. */
const pinnedOnlyTabFilter: ClipFilterItemDto = {
  displayName: "置顶",
  type: "star",
  itemType: 0x1,
  starType: 0
};

function isPinnedOnlyTabFilter(filter: ClipFilterItemDto): boolean {
  return filter.displayName === "置顶" && filter.type === "star";
}

function isPinnedOnlyTabCategory(category: ClipCategory): boolean {
  return category === getFilterKey(pinnedOnlyTabFilter);
}

function isDefaultCategoryFilter(filter: ClipFilterItemDto): boolean {
  return filter.starType === 0
    && filter.itemType === 0x1
    && (filter.type === "all" || filter.displayName === "默认");
}

function buildBaseFiltersWithOptionalPinned(
  filters: ClipFilterItemDto[],
  separatePinned: boolean
): ClipFilterItemDto[] {
  const built = buildBaseFilters(filters);
  if (!separatePinned) {
    return built;
  }

  const defaultIndex = built.findIndex(isDefaultCategoryFilter);
  if (defaultIndex < 0) {
    const insertAt = built.length > 0 ? 1 : 0;
    const next = [...built];
    next.splice(insertAt, 0, pinnedOnlyTabFilter);
    return next;
  }

  const next = [...built];
  next.splice(defaultIndex + 1, 0, pinnedOnlyTabFilter);
  return next;
}

function newPresetId(): string {
  if (typeof crypto !== "undefined" && "randomUUID" in crypto) {
    return crypto.randomUUID();
  }
  return `pf_${Date.now()}_${Math.random().toString(36).slice(2, 9)}`;
}

function customPresetUsesForegroundToken(
  presets: CustomProcessFilterPreset[],
  activeId: string | null
): boolean {
  if (activeId == null) {
    return false;
  }
  const preset = presets.find((p) => p.id === activeId);
  return preset?.includeExeNames.some((x) => x.trim().toLowerCase() === "foreground") ?? false;
}

function isForegroundProcessToken(exe: string): boolean {
  return exe.trim().toLowerCase() === "foreground";
}

/** Strip trailing .exe for UI labels and tooltips (Windows process base name). */
function stripWindowsExeSuffixForDisplay(name: string): string {
  const t = name.trim();
  if (!t || isForegroundProcessToken(t)) {
    return t;
  }
  return /\.exe$/i.test(t) ? t.slice(0, -4) : t;
}

/** When displayName is empty, derive a short label from selected exes + optional foreground token. */
function buildAutoProcessFilterTitle(includeExeNames: string[]): string {
  const exes = includeExeNames
    .filter((x) => !isForegroundProcessToken(x))
    .map(stripWindowsExeSuffixForDisplay);
  const hasForeground = includeExeNames.some(isForegroundProcessToken);
  const exePart = exes.join(", ");
  if (hasForeground && exePart.length > 0) {
    return `${exePart} · 前台`;
  }
  if (hasForeground) {
    return "前台";
  }
  if (exePart.length > 0) {
    return exePart;
  }
  return "进程筛选";
}

function getProcessFilterPresetDisplayLabel(preset: CustomProcessFilterPreset): string {
  const custom = preset.displayName.trim();
  return custom.length > 0 ? custom : buildAutoProcessFilterTitle(preset.includeExeNames);
}

/** Collapse horizontal whitespace only; keep newlines so path detection can truncate per line. */
function normalizeClipListDisplayText(raw: string): string {
  return raw
    .replace(/\r\n?/g, "\n")
    .replace(/[^\S\n]+/g, " ")
    .replace(/ *\n */g, "\n")
    .trim();
}

/** UTF-16 substring ranges into `text` when the host omitted hit spans (or they failed to join). */
function fallbackHighlightHitRanges(text: string, query: string): ClipHighlightHitRange[] {
  const q = query.trim();
  if (!q || !text) {
    return [];
  }
  const idx = text.toLowerCase().indexOf(q.toLowerCase());
  if (idx < 0) {
    return [];
  }
  return [{ start: idx, end: idx + q.length }];
}

function getFileName(path: string): string {
  const firstLine = path.split(/\r?\n/)[0]?.trim() ?? "";
  const normalized = firstLine.trim();
  if (!normalized) {
    return "";
  }
  const parts = normalized.split(/[\\/]/);
  return parts[parts.length - 1] || normalized;
}

function coalesceNonNegativeByteSize(
  fromHead: number | null | undefined,
  fromList: number | null | undefined
): number | null {
  if (fromHead != null && Number.isFinite(fromHead) && fromHead >= 0) {
    return fromHead;
  }
  if (fromList != null && Number.isFinite(fromList) && fromList >= 0) {
    return fromList;
  }
  return null;
}

function formatFileSize(sizeBytes: number | null | undefined): string {
  if (typeof sizeBytes !== "number" || !Number.isFinite(sizeBytes) || sizeBytes < 0) {
    return "";
  }

  const units = ["B", "KB", "MB", "GB", "TB"];
  let size = sizeBytes;
  let unitIndex = 0;
  while (size >= 1024 && unitIndex < units.length - 1) {
    size /= 1024;
    unitIndex += 1;
  }

  if (unitIndex === 0) {
    return `${Math.round(size)}${units[unitIndex]}`;
  }

  const rounded = Math.round(size * 100) / 100;
  return `${rounded}${units[unitIndex]}`;
}

function formatListImageMetaLine(
  dim: { w: number; h: number } | undefined,
  sizeBytes: number | null | undefined
): string | undefined {
  if (!dim && (sizeBytes == null || sizeBytes < 0)) {
    return undefined;
  }
  return `${dim ? `${dim.w}×${dim.h}` : ""}${dim && sizeBytes != null ? " · " : ""}${
    sizeBytes != null ? formatFileSize(sizeBytes) : ""
  }`;
}

function formatNaturalTime(value: string): string {
  const timestamp = Date.parse(value);
  if (!Number.isFinite(timestamp)) {
    return "";
  }

  const now = Date.now();
  const diffMs = now - timestamp;
  const absDiffMs = Math.abs(diffMs);
  const minuteMs = 60 * 1000;
  const hourMs = 60 * minuteMs;
  const dayMs = 24 * hourMs;
  if (absDiffMs < 15 * 1000) {
    return "刚刚";
  }

  const rtf = new Intl.RelativeTimeFormat("zh-CN", { numeric: "auto" });
  if (absDiffMs < hourMs) {
    const minuteRounded = Math.round((timestamp - now) / minuteMs);
    // zh-CN Intl returns "此刻" for 0 minutes; show "刚刚" to match product wording.
    if (minuteRounded === 0) {
      return "刚刚";
    }
    return rtf.format(minuteRounded, "minute");
  }
  if (absDiffMs < dayMs) {
    return rtf.format(Math.round((timestamp - now) / hourMs), "hour");
  }
  if (absDiffMs < 30 * dayMs) {
    return rtf.format(Math.round((timestamp - now) / dayMs), "day");
  }

  const target = new Date(timestamp);
  const current = new Date(now);
  if (target.getFullYear() === current.getFullYear()) {
    return `${target.getMonth() + 1}月${target.getDate()}日`;
  }

  return `${target.getFullYear()}年${target.getMonth() + 1}月${target.getDate()}日`;
}

function isClipPageSearchInput(el: Element | null | undefined): boolean {
  return el != null && el.classList.contains("filterbox-input");
}

/** Do not map Enter to list paste while typing or inside modal panels (WebView target quirks). */
function shouldDeferEnterPasteToBrowser(event: KeyboardEvent<Element>): boolean {
  const t = event.target instanceof Element ? event.target : null;
  const active = document.activeElement instanceof Element ? document.activeElement : null;
  // Toolbar search box: Enter pastes like when focus is on the list (not default form submit).
  if (isClipPageSearchInput(t) || isClipPageSearchInput(active)) {
    return false;
  }

  return shouldDeferListKeyboardShortcutToBrowser(t, active, event.target);
}

/** Keep Space / arrow shortcuts out of text fields, modals, and the toolbar search box. */
function shouldDeferListKeyboardShortcutToBrowser(
  t: Element | null,
  active: Element | null,
  target: EventTarget | null
): boolean {
  if (isClipPageSearchInput(t) || isClipPageSearchInput(active)) {
    return true;
  }

  if (isEditableTextKeyboardTarget(target)) {
    return true;
  }
  if (isEditableTextKeyboardTarget(document.activeElement)) {
    return true;
  }
  const modalSelector = ".clip-clear-dialog-overlay, .clip-filter-panel, .clip-process-filter-editor, .clip-filter-tabs-editor";
  if (t?.closest(modalSelector)) {
    return true;
  }
  return active?.closest(modalSelector) != null;
}

function isSearchActivatorKey(event: KeyboardEvent<HTMLDivElement>): boolean {
  if (event.ctrlKey || event.metaKey || event.altKey) {
    return false;
  }
  if (event.key === "Process") {
    return false;
  }
  // Space is list multi-select in ClipboardPage, not "type to search".
  if (event.key === " " || event.key === "Spacebar") {
    return false;
  }
  return event.key.length === 1;
}

function isArrowNavigationKey(key: string): boolean {
  return (
    key === "ArrowUp" ||
    key === "ArrowDown" ||
    key === "ArrowLeft" ||
    key === "ArrowRight"
  );
}

/**
 * List/category arrow shortcuts only apply to plain arrows (Shift kept for range selection).
 * Ctrl/Alt/Meta combos are left to the browser or other handlers.
 */
function hasArrowNavigationShortcutBlockingModifiers(
  event: Pick<KeyboardEvent, "ctrlKey" | "metaKey" | "altKey">
): boolean {
  return event.ctrlKey || event.metaKey || event.altKey;
}

function parseDigitFromKeyboardEvent(event: Pick<KeyboardEvent, "key" | "code">): number | null {
  const k = event.key;
  if (k >= "0" && k <= "9") {
    return Number(k);
  }
  const m = /^Numpad(\d)$/.exec(event.code);
  if (m) {
    return Number(m[1]);
  }
  return null;
}

/**
 * Fingerprint for clip list rows. loadList skips setItems when unchanged; it must include every
 * ClipItemDto field that affects the row UI, otherwise edits/patches won't refresh the list.
 */
function clipItemDtoListFingerprint(x: ClipItemDto): string {
  return JSON.stringify({
    id: x.id,
    isTop: x.isTop,
    kind: x.kind,
    createTime: x.createTime,
    lastAccess: x.lastAccess,
    title: x.title,
    summary: x.summary,
    displayText: x.displayText,
    highlightedText: x.highlightedText,
    highlightHitRanges: x.highlightHitRanges ?? [],
    fileCount: x.fileCount,
    filePaths: x.filePaths,
    sourceProcessName: x.sourceProcessName,
    imageSizeBytes: x.imageSizeBytes ?? null,
    textLength: x.textLength ?? null,
    hasDetails: x.hasDetails
  });
}

const hostToolbarFocusSearchParam = "focusSearch";
/** A refresh stuck this long is treated as lost so later pushes are not dropped. */
const staleRefreshTakeoverMs = 8000;

function readWarmClipboardListCache(): ClipboardListCacheSnapshot | null {
  const cached = readClipboardListCache();
  if (cached == null || !Array.isArray(cached.items)) {
    return null;
  }
  // Successful empty results retain the selected filters across remounts.
  return cached;
}

export function ClipboardPage(): JSX.Element {
  const warmClipboardCacheRef = useRef(readWarmClipboardListCache());
  const warmClipboardCache = warmClipboardCacheRef.current;
  if (warmClipboardCache?.items.length) {
    upsertClipSourceItems(warmClipboardCache.items);
  }
  const { pathname } = useLocation();
  const isClipboardRoute = isClipHostClipboardRoute(pathname);
  const { showToast } = useToast();
  const [searchParams, setSearchParams] = useSearchParams();
  const pathnameForHostRef = useRef("/clipboard");
  const clipEditorOpenForHostRef = useRef(false);
  const usingNumberKeyToPasteRef = useRef(true);
  const pageSize = 100;
  /** Debounce list API on search keystrokes (FilterBox updates `query` every char). */
  const searchDebounceMs = 90;
  const disconnectedPollMs = 800;
  const hiddenPollMs = 2000;
  const emptyListMaxPolls = 8;
  /** After this idle period, scroll list to top and clear selection (keyboard/mouse/scroll resets timer). */
  const listIdleResetMs = 60_000;
  const [connected, setConnected] = useState(() => warmClipboardCache != null);
  const [wsConnected, setWsConnected] = useState(false);
  /** True only after WS stays open briefly — avoids flapping disconnected error while the socket is settling. */
  const [wsDisplayConnected, setWsDisplayConnected] = useState(false);
  const [items, setItems] = useState<ClipItemDto[]>(() => warmClipboardCache?.items ?? []);
  const [query, setQueryState] = useState(() => warmClipboardCache?.query ?? "");
  const latestQueryRef = useRef(query);
  // Native callbacks can share a React batch. Publish each query change before
  // the next callback decides whether a digit searches or pastes a visible slot.
  function setQuery(value: string | ((prev: string) => string)): void {
    const next = typeof value === "function" ? value(latestQueryRef.current) : value;
    latestQueryRef.current = next;
    setQueryState(next);
  }
  const [debouncedQuery, setDebouncedQuery] = useState(() => warmClipboardCache?.query ?? "");
  const [selectedIds, setSelectedIdsState] = useState<string[]>(() => warmClipboardCache?.selectedIds ?? []);
  const [error, setError] = useState<string>("");
  const [displayError, setDisplayError] = useState<string>("");
  const dismissImageHoverPreviewImmediateRef = useRef<() => void>(() => {});
  const listSettings = useClipListSettings({
    onError: (message) => setError(message),
    onImageHoverPreviewDisabled: () => dismissImageHoverPreviewImmediateRef.current(),
    isActiveRoute: isClipboardRoute
  });
  const {
    separatePinnedUi,
    clipListTabMode,
    clipListImageHoverPreviewEnabled,
    clipListImagePreviewMaxHeightPx,
    clipListLayoutDensity,
    resolvedAppearance,
    appearanceSlot,
    customAppearance,
    dismissBehavior,
    enableNoFocusMode,
    bottomToolbarSettingsOpen,
    setBottomToolbarSettingsOpen,
    clipListExecuteMode,
    beginConfigRead,
    usingNumberKeyToPaste,
    handleClipListLayoutDensityChange,
    handleClipListAppearanceSlotChange,
    handleCustomAppearanceChange,
    handleCopyPresetToCustom,
    handleClipListImagePreviewMaxHeightChange,
    handleClipListExecuteModeChange,
    handleSeparatePinnedUiChange,
    handleClipListImageHoverPreviewChange,
    handleDismissBehaviorChange,
    handleEnableNoFocusModeChange
  } = listSettings;
  const [filterPopupOpen, setFilterPopupOpen] = useState(false);
  const [clearConfirmOpen, setClearConfirmOpen] = useState(false);
  const [filterItems, setFilterItems] = useState<ClipFilterItemDto[]>(
    () => warmClipboardCache?.filterItems ?? defaultFilterItems
  );
  const initialBaseFilters = buildBaseFilters(defaultFilterItems);
  const [category, setCategory] = useState<ClipCategory>(
    () =>
      warmClipboardCache?.category ??
      (initialBaseFilters[0] ? getFilterKey(initialBaseFilters[0]) : "all")
  );
  const {
    pending: deferredClearPending,
    secondsLeft: deferredClearSecondsLeft,
    scheduleFromResult: scheduleDeferredClear,
    cancelPending: cancelDeferredClear
  } = useClipDeferredClear();
  const [clipEditorOpen, setClipEditorOpen] = useState(false);
  const [clipEditorItemId, setClipEditorItemId] = useState<string | null>(null);
  /** Split view: list left, same ClipItem editor as /editor on the right */
  const [clipInlineEditOpen, setClipInlineEditOpen] = useState(false);
  /** Stable target for inline editor — must not be derived from list index (new rows shift indices). */
  const [clipInlineEditItemId, setClipInlineEditItemId] = useState<string | null>(null);
  const [addTextOpen, setAddTextOpen] = useState(false);
  const [addTextDraft, setAddTextDraft] = useState("");
  const [addTextLineByLine, setAddTextLineByLine] = useState(true);
  const addTextAreaRef = useRef<HTMLTextAreaElement | null>(null);
  const [advancedFilter, setAdvancedFilter] = useState<AdvancedFilterState>(
    () => warmClipboardCache?.advancedFilter ?? DEFAULT_ADVANCED_FILTER
  );
  const [customProcessFilterPresets, setCustomProcessFilterPresets] = useState<CustomProcessFilterPreset[]>([]);
  const processPresetStoreRef = useRef<ProcessFilterPresetStore | null>(null);
  if (processPresetStoreRef.current === null) processPresetStoreRef.current = new ProcessFilterPresetStore();
  const processPresetMountedRef = useRef(false);
  const processPresetLoadGenerationRef = useRef(0);
  const processPresetEditorGenerationRef = useRef(0);
  const processPresetBusyRef = useRef(false);
  const [processPresetReady, setProcessPresetReady] = useState(false);
  const [processPresetLoading, setProcessPresetLoading] = useState(false);
  const [processPresetSaving, setProcessPresetSaving] = useState(false);
  const [processPresetError, setProcessPresetError] = useState("");
  const [activeCustomProcessFilterId, setActiveCustomProcessFilterId] = useState<string | null>(
    () => warmClipboardCache?.activeCustomProcessFilterId ?? null
  );
  const latestProcessFilterPayloadRef = useRef<ClipProcessFilterSpecDto | undefined>(undefined);
  const [processFilterEditorOpen, setProcessFilterEditorOpen] = useState(false);
  const [filterTabsEditorOpen, setFilterTabsEditorOpen] = useState(false);
  const [filterTabsEditorValue, setFilterTabsEditorValue] = useState("");
  const [filterTabsEditorError, setFilterTabsEditorError] = useState("");
  const [filterTabsEditorSaving, setFilterTabsEditorSaving] = useState(false);
  const [filterTabsEpoch, setFilterTabsEpoch] = useState(0);
  const [processCatalog, setProcessCatalog] = useState<ClipSourceProcessOptionDto[]>([]);
  const [processCatalogLoadError, setProcessCatalogLoadError] = useState("");
  const [editorDisplayName, setEditorDisplayName] = useState("");
  const [editorSelectedExes, setEditorSelectedExes] = useState<Set<string>>(() => new Set());
  const [editorIncludeForeground, setEditorIncludeForeground] = useState(false);
  const processPresetAddDraftRef = useRef("");
  const processPresetPendingAddRef = useRef<{ draft: string; id: string } | null>(null);
  processPresetAddDraftRef.current = JSON.stringify([editorDisplayName, [...editorSelectedExes], editorIncludeForeground]);
  const [presetRenameId, setPresetRenameId] = useState<string | null>(null);
  const [presetRenameDraft, setPresetRenameDraft] = useState("");
  const presetRenameIdRef = useRef<string | null>(null);
  const presetRenameDraftRef = useRef("");
  presetRenameIdRef.current = presetRenameId;
  presetRenameDraftRef.current = presetRenameDraft;
  const [activeIndex, setActiveIndexState] = useState<number>(() => warmClipboardCache?.activeIndex ?? -1);
  const [anchorIndex, setAnchorIndexState] = useState<number>(() => warmClipboardCache?.anchorIndex ?? -1);
  const [total, setTotal] = useState(() => warmClipboardCache?.total ?? 0);
  const [hasMore, setHasMore] = useState(() => warmClipboardCache?.hasMore ?? false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [initialLoaded, setInitialLoaded] = useState(() => warmClipboardCache != null);
  /**
   * True when list content overflows (scrollbar). Optimistic default `true` so the manual
   * "加载更多" control stays hidden until overflow is confirmed non-scrollable — avoids flash
   * from empty-list / keep-alive-hidden (0-height) measurements.
   */
  const [listScrollable, setListScrollable] = useState(true);
  /** False until a visible-layout measure has settled; gates load-more chrome. */
  const [listOverflowSettled, setListOverflowSettled] = useState(false);
  const listScrollableRef = useRef(true);
  const listOverflowSettledRef = useRef(false);
  /** Listbox floating "回到开头" — only when list is scrolled away from the top. */
  const [showScrollToTopButton, setShowScrollToTopButton] = useState(false);
  const [sessionReady, setSessionReady] = useState(false);
  /** Do not block the first list fetch on hung host RPCs (empty 总数: 0). */
  const [listBootstrapReady, setListBootstrapReady] = useState(true);
  /** Re-run session+realtime bootstrap after a failed create (Vite proxy 500 during host restart). */
  const [realtimeEpoch, setRealtimeEpoch] = useState(0);
  /** Dev: debug-bar port override — recreate WebSession / SignalR / WS against the new backend. */
  const [devPortReloadToken, setDevPortReloadToken] = useState(0);
  /** After first realtime/session bootstrap attempt finishes (avoids "未连接" flash on cold load / StrictMode). */
  const [connectionUiSettled, setConnectionUiSettled] = useState(false);
  const [contextMenu, setContextMenu] = useState<ClipContextMenuState | null>(null);
  const [fifoPanel, setFifoPanel] = useState<FifoPasteQueuePanelState | null>(null);
  const [pinOverlayStatus, setPinOverlayStatus] = useState<ClipPinOverlayStatusDto>({
    snipasteAvailable: false,
    pixPinAvailable: false
  });
  const initialLoadedRef = useRef(warmClipboardCache != null);
  const [fileInfoMap, setFileInfoMap] = useState<Record<string, ClipFileInfoDto[]>>({});
  /** Primary-line absolute paths (text-like rows): server `GET /clip/path-existence` result. */
  const [listPathExistence, setListPathExistence] = useState<Record<string, boolean>>({});
  const listPathExistenceRef = useRef<Record<string, boolean>>({});
  listPathExistenceRef.current = listPathExistence;
  const pathExistenceFetchInFlightRef = useRef(new Set<string>());
  /** Integer layout box after layout-scale + list height cap (reduces fractional-scale blur). */
  const [imageDisplaySizes, setImageDisplaySizes] = useState<Record<string, { dispW: number; dispH: number }>>({});
  /** Intrinsic pixel size from decoded image (for list badge). */
  const [imageNaturalById, setImageNaturalById] = useState<Record<string, { w: number; h: number }>>({});
  /** Intrinsic pixel size from file-chip thumbnails keyed by absolute path. */
  const [imageNaturalByPath, setImageNaturalByPath] = useState<Record<string, { w: number; h: number }>>({});
  /** Byte length from optional HEAD on image URL (when server sends Content-Length). */
  const [imageBytesById, setImageBytesById] = useState<Record<string, number>>({});
  const imageByteProbeStartedRef = useRef(new Set<string>());
  const imageHoverHideTimerRef = useRef<number | null>(null);
  const [imageHoverPreviewItemId, setImageHoverPreviewItemId] = useState<string | null>(null);
  /** When set, hover portal uses this URL instead of clip item image API (local file path previews). */
  const [imageHoverPreviewSrc, setImageHoverPreviewSrc] = useState<string | null>(null);
  /** Thumbnail `<img>` — `ClipImageHoverPreviewPortal` positions only from this element. */
  const [imageHoverTarget, setImageHoverTarget] = useState<HTMLElement | null>(null);
  const loadingMoreRef = useRef(false);
  /** Previous scrollTop for detecting user-initiated downward scroll. */
  const lastListScrollTopRef = useRef(0);
  /** Ignore scroll-based loadMore until this time (ms since performance.now) to skip layout-driven scroll jumps. */
  const ignoreScrollLoadUntilRef = useRef(0);
  /** Bumped on each full list refresh so stale HTTP responses cannot overwrite newer tab/filter results. */
  const listRequestSeqRef = useRef(0);
  /** Hung WebView postMessage + 800ms poll otherwise abandons every request before the 8s timeout. */
  const listFetchInFlightRef = useRef(0);
  const listFetchStartedAtRef = useRef(0);
  const listRef = useRef<HTMLUListElement | null>(null);
  const listIdleResetTimerRef = useRef<number | null>(null);
  const listLastInteractionAtRef = useRef(performance.now());
  const listHiddenAtRef = useRef<number | null>(null);
  const appRef = useRef<HTMLDivElement | null>(null);
  const contextMenuRef = useRef<HTMLDivElement | null>(null);
  const fifoPanelRef = useRef<HTMLDivElement | null>(null);
  const filterPopupRef = useRef<HTMLDivElement | null>(null);
  const searchInputRef = useRef<HTMLInputElement | null>(null);
  /** Refs for Win32 no-focus digit paste; updated when `visibleItems` / `clipInlineEditOpen` are computed. */
  const visibleItemsForHostRef = useRef<ClipItemDto[]>([]);
  const selectedIdsForHostRef = useRef(selectedIds);
  const activeIndexForHostRef = useRef(activeIndex);
  const anchorIndexForHostRef = useRef(anchorIndex);
  // Native callbacks can arrive in one React batch. Keep every selection write
  // visible to the next callback without forcing a render for each key.
  function setSelectedIds(value: string[] | ((prev: string[]) => string[])): void {
    const next = typeof value === "function" ? value(selectedIdsForHostRef.current) : value;
    selectedIdsForHostRef.current = next;
    setSelectedIdsState(next);
  }
  function setActiveIndex(value: number | ((prev: number) => number)): void {
    const next = typeof value === "function" ? value(activeIndexForHostRef.current) : value;
    activeIndexForHostRef.current = next;
    setActiveIndexState(next);
  }
  function setAnchorIndex(value: number | ((prev: number) => number)): void {
    const next = typeof value === "function" ? value(anchorIndexForHostRef.current) : value;
    anchorIndexForHostRef.current = next;
    setAnchorIndexState(next);
  }
  const openSelectionContextMenuFromKeyboardRef = useRef<() => void>(() => {});
  const dispatchNavigationKeyForHostRef = useRef<(key: string, shiftKey?: boolean) => void>(() => {});
  const clipInlineEditOpenForHostRef = useRef(false);

  /** When true, list/tab arrow shortcuts (and no-focus digit paste) must not run (dialogs, menus, …). */
  const skipClipArrowNavigationRef = useRef(false);
  skipClipArrowNavigationRef.current =
    filterPopupOpen ||
    bottomToolbarSettingsOpen ||
    clearConfirmOpen ||
    addTextOpen ||
    clipEditorOpen ||
    processFilterEditorOpen ||
    filterTabsEditorOpen ||
    contextMenu != null ||
    imageHoverPreviewItemId != null;

  pathnameForHostRef.current = isClipboardRoute
    ? pathname && pathname.length > 0
      ? pathname
      : "/clipboard"
    : "/clipboard";
  clipEditorOpenForHostRef.current = clipEditorOpen;
  usingNumberKeyToPasteRef.current = usingNumberKeyToPaste;

  const escapeLayerOpenRef = useRef(false);
  escapeLayerOpenRef.current = skipClipArrowNavigationRef.current || clipInlineEditOpen || fifoPanel != null;

  /** Win32 no-focus host calls search/navigation helpers via ExecuteScript (see ClipHost). */
  useEffect(() => {
    if (!isClipboardRoute) {
      return;
    }
    type MultiSelectToolbarAction = "ascending" | "descending" | "clear";
    type ClipHostFakeFocusSearchApi = {
      pasteByVisibleSlot: (digit0To9: number) => void;
      routeDigitKey: (digit0To9: number, repeat?: boolean) => void;
      appendSearchChar: (ch: string) => void;
      backspaceSearch: () => void;
      handleEscape: () => boolean;
      hasEscapeLayer: () => boolean;
      focusSearch: () => void;
      focusSearchIme: () => void;
      dispatchNavigationKey: (key: string, shiftKey?: boolean) => void;
      runMultiSelectToolbarAction: (action: MultiSelectToolbarAction) => void;
      openSelectionContextMenu: () => void;
    };

    const isCurrentList = (): boolean =>
      w.__clipHostFakeFocusSearch === api && !escapeLayerOpenRef.current;
    const focusSearchInputAtEnd = (): void => {
      if (!isCurrentList()) {
        return;
      }
      const route = pathnameForHostRef.current;
      const editing = clipEditorOpenForHostRef.current || clipInlineEditOpenForHostRef.current;
      postClipboardHostChrome(route, editing, true);
      requestAnimationFrame(() => {
        requestAnimationFrame(() => {
          if (!isCurrentList()) {
            return;
          }
          const el = searchInputRef.current;
          if (!el) {
            return;
          }
          el.focus();
          const end = el.value.length;
          el.setSelectionRange(end, end);
        });
      });
    };

    const appendSearchChar = (ch: string): void => {
      if (!isCurrentList() || !ch || ch.length !== 1) {
        return;
      }
      setQueryForHostRef.current((prev) => prev + ch);
    };

    const api: ClipHostFakeFocusSearchApi = {
      focusSearch: focusSearchInputAtEnd,
      focusSearchIme: focusSearchInputAtEnd,
      dispatchNavigationKey: (key: string, shiftKey = false) => {
        if (isCurrentList()) {
          dispatchNavigationKeyForHostRef.current(key, shiftKey);
        }
      },
      appendSearchChar,
      backspaceSearch: () => {
        if (!isCurrentList()) {
          return;
        }
        setQueryForHostRef.current((prev) => prev.slice(0, -1));
      },
      handleEscape: (): boolean => false,
      hasEscapeLayer: (): boolean => escapeLayerOpenRef.current,
      routeDigitKey: (digit0To9: number, repeat = false) => {
        if (!isCurrentList()) {
          return;
        }
        if (usingNumberKeyToPasteRef.current && !latestQueryRef.current) {
          if (repeat) return;
          api.pasteByVisibleSlot(digit0To9);
          return;
        }
        appendSearchChar(String(digit0To9));
      },
      pasteByVisibleSlot: (digit0To9: number) => {
        if (!isCurrentList() || !usingNumberKeyToPasteRef.current) {
          return;
        }
        const items = visibleItemsForHostRef.current;
        if (items.length === 0) {
          return;
        }
        let idx: number;
        if (digit0To9 === 0) {
          idx = 9;
        } else if (digit0To9 >= 1 && digit0To9 <= 9) {
          idx = digit0To9 - 1;
        } else {
          return;
        }
        if (idx >= items.length) {
          return;
        }
        const id = items[idx].id;
        setSelectedIds([id]);
        setActiveIndex(idx);
        setAnchorIndex(idx);
        void (async () => {
          try {
            setError("");
            await clipApi.multiPaste({
              ids: [id],
              mode: "selection",
              sourceHandle: getExecutionSourceHandle()
            });
          } catch (err) {
            setError((err as Error).message);
          }
        })();
      },
      runMultiSelectToolbarAction: (action) => {
        if (!isCurrentList()) {
          return;
        }
        const ids = selectedIdsForHostRef.current;
        if (ids.length <= 1) {
          return;
        }
        if (action === "clear") {
          setSelectedIds([]);
          setAnchorIndex(-1);
          const items = visibleItemsForHostRef.current;
          if (items.length > 0) {
            setActiveIndex(0);
          } else {
            setActiveIndex(-1);
          }
          return;
        }
        const mode = action === "ascending" ? "ascending" : "descending";
        void (async () => {
          try {
            setError("");
            await clipApi.multiPaste({
              ids: [...ids],
              mode,
              sourceHandle: getExecutionSourceHandle()
            });
          } catch (err) {
            setError((err as Error).message);
          }
        })();
      },
      openSelectionContextMenu: () => {
        if (!isCurrentList()) {
          return;
        }
        openSelectionContextMenuFromKeyboardRef.current();
      }
    };
    const w = window as Window & { __clipHostFakeFocusSearch?: ClipHostFakeFocusSearchApi };
    w.__clipHostFakeFocusSearch = api;
    return () => {
      if (w.__clipHostFakeFocusSearch === api) {
        delete w.__clipHostFakeFocusSearch;
      }
    };
  }, [isClipboardRoute]);

  /** Verb / host: URL contains ?focusSearch=1 — strip it and focus the toolbar search (same UX as Win32 fake-focus F). */
  useEffect(() => {
    if (!isClipboardRoute) {
      return;
    }
    if (searchParams.get(hostToolbarFocusSearchParam) !== "1") {
      return;
    }
    const rest = new URLSearchParams(searchParams);
    rest.delete(hostToolbarFocusSearchParam);
    setSearchParams(rest, { replace: true });
    const w = window as Window & { __clipHostFakeFocusSearch?: unknown };
    const api = w.__clipHostFakeFocusSearch;
    const isCurrentSearchPage = (): boolean =>
      api != null && w.__clipHostFakeFocusSearch === api && !escapeLayerOpenRef.current;
    if (!isCurrentSearchPage()) {
      return;
    }
    const path = pathname && pathname.length > 0 ? pathname : "/clipboard";
    const qs = rest.toString();
    const routeForChrome = qs ? `${path}?${qs}` : path;
    postClipboardHostChrome(routeForChrome, false, true);
    requestAnimationFrame(() => {
      requestAnimationFrame(() => {
        if (!isCurrentSearchPage()) {
          return;
        }
        const el = searchInputRef.current;
        if (!el) {
          return;
        }
        el.focus();
        const end = el.value.length;
        el.setSelectionRange(end, end);
      });
    });
  }, [searchParams, setSearchParams, pathname, isClipboardRoute]);


  const refreshInFlightRef = useRef(false);
  const refreshStartedAtRef = useRef(0);
  const refreshPendingRef = useRef(false);
  const clearDisplayErrorTimerRef = useRef<number | null>(null);
  const setQueryForHostRef = useRef<(value: string | ((prev: string) => string)) => void>(() => {});
  setQueryForHostRef.current = setQuery;
  const latestCategoryRef = useRef<ClipCategory>(category);
  const latestSeparatePinnedRef = useRef(separatePinnedUi);
  const latestAdvancedFilterRef = useRef<AdvancedFilterState>(advancedFilter);
  const latestActiveCustomProcessFilterIdRef = useRef<string | null>(null);
  const latestCustomProcessPresetsRef = useRef<CustomProcessFilterPreset[]>([]);
  const autoSelectFirstOnCategoryChangeRef = useRef(warmClipboardCache == null);
  /** Used so realtime refresh refetches at least as many rows as currently shown (avoids shrinking list + scroll jump). */
  const itemsLengthRef = useRef(warmClipboardCache?.items.length ?? 0);
  const itemsSignatureRef = useRef(warmClipboardCache?.itemsSignature ?? "");
  /** After settings remount, preferTake from warm cache once so we do not shrink then grow. */
  const warmRemountPreferTakeRef = useRef(
    warmClipboardCache != null ? Math.max(pageSize, warmClipboardCache.items.length) : null
  );
  const hasMultiSelection = selectedIds.length > 1;
  const visibleItems = useMemo(() => items, [items]);
  visibleItemsForHostRef.current = visibleItems;
  clipInlineEditOpenForHostRef.current = clipInlineEditOpen;

  const scrollTopButtonThresholdPx = 4;
  function syncScrollToTopButtonVisibility(el: HTMLUListElement): void {
    const show = el.scrollTop > scrollTopButtonThresholdPx;
    setShowScrollToTopButton((prev) => (prev === show ? prev : show));
  }

  useEffect(() => {
    if (!clipInlineEditOpen || !clipInlineEditItemId) {
      return;
    }
    const idx = visibleItems.findIndex((x) => x.id === clipInlineEditItemId);
    if (idx < 0) {
      setClipInlineEditItemId(null);
      return;
    }
    setActiveIndex((cur) => (cur === idx ? cur : idx));
    setAnchorIndex((cur) => (cur === idx ? cur : idx));
    setSelectedIds((prev) =>
      prev.length === 1 && prev[0] === clipInlineEditItemId ? prev : [clipInlineEditItemId]
    );
  }, [visibleItems, clipInlineEditOpen, clipInlineEditItemId]);

  const selectedItemMap = useMemo(() => {
    const set = new Set(selectedIds);
    const map = new Map<string, ClipItemDto>();
    for (const item of visibleItems) {
      if (set.has(item.id)) {
        map.set(item.id, item);
      }
    }
    return map;
  }, [visibleItems, selectedIds]);
  const activeFilters = filterItems.length > 0 ? filterItems : defaultFilterItems;
  const baseFilters = useMemo(
    () => buildBaseFiltersWithOptionalPinned(activeFilters, separatePinnedUi),
    [activeFilters, separatePinnedUi]
  );
  const latestBaseFiltersRef = useRef<ClipFilterItemDto[]>(baseFilters);
  latestBaseFiltersRef.current = baseFilters;

  const activeProcessFilterPayload = useMemo((): ClipProcessFilterSpecDto | undefined => {
    if (activeCustomProcessFilterId == null) {
      return undefined;
    }
    const preset = customProcessFilterPresets.find((p) => p.id === activeCustomProcessFilterId);
    if (preset == null || preset.includeExeNames.length === 0) {
      return undefined;
    }
    return { includeExeNames: [...preset.includeExeNames] };
  }, [activeCustomProcessFilterId, customProcessFilterPresets]);

  const { categoryTabsRef, isCategoryTabIconOnly } = useCategoryTabsOverflowCompact(
    baseFilters,
    clipListTabMode,
    customProcessFilterPresets.length,
    activeCustomProcessFilterId
  );

  const categoryTabCount =
    baseFilters.length + customProcessFilterPresets.length + 2;

  const persistentErrorText = useMemo(() => {
    if (displayError) {
      return displayError;
    }
    if (!connectionUiSettled) {
      return "";
    }
    if (!connected && !wsDisplayConnected) {
      return "未连接后端";
    }
    return "";
  }, [displayError, connectionUiSettled, connected, wsDisplayConnected]);

  useEffect(() => {
    if (clearDisplayErrorTimerRef.current !== null) {
      window.clearTimeout(clearDisplayErrorTimerRef.current);
      clearDisplayErrorTimerRef.current = null;
    }

    if (error) {
      setDisplayError(error);
      return;
    }

    // Keep the error label briefly after recovery to avoid flicker during fast reconnect/poll cycles.
    clearDisplayErrorTimerRef.current = window.setTimeout(() => {
      setDisplayError("");
      clearDisplayErrorTimerRef.current = null;
    }, 1800);
  }, [error]);

  useLayoutEffect(() => {
    if (!wsConnected) {
      setWsDisplayConnected(false);
      return;
    }
    const timer = window.setTimeout(() => {
      setWsDisplayConnected(true);
    }, 320);
    return () => {
      window.clearTimeout(timer);
    };
  }, [wsConnected]);

  useEffect(
    () => () => {
      if (imageHoverHideTimerRef.current != null) {
        window.clearTimeout(imageHoverHideTimerRef.current);
        imageHoverHideTimerRef.current = null;
      }
    },
    []
  );

  useEffect(() => {
    if (!isClipboardRoute) {
      return;
    }
    const route = pathname && pathname.length > 0 ? pathname : "/clipboard";
    const editing = clipEditorOpen || clipInlineEditOpen;
    postClipboardHostChrome(route, editing, editing);
  }, [pathname, clipEditorOpen, clipInlineEditOpen, isClipboardRoute]);

  useEffect(() => {
    if (!import.meta.env.DEV) {
      return;
    }
    const onDevPortOverrideChanged = (): void => {
      setDevPortReloadToken((t) => t + 1);
    };
    window.addEventListener(devApiPortOverrideChangedEventName, onDevPortOverrideChanged);
    return () => {
      window.removeEventListener(devApiPortOverrideChangedEventName, onDevPortOverrideChanged);
    };
  }, []);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      setDebouncedQuery(query);
    }, searchDebounceMs);
    return () => {
      window.clearTimeout(timer);
    };
  }, [query]);

  useEffect(() => {
    latestCategoryRef.current = category;
    autoSelectFirstOnCategoryChangeRef.current = true;
  }, [category]);

  useEffect(() => {
    latestSeparatePinnedRef.current = separatePinnedUi;
  }, [separatePinnedUi]);

  useEffect(() => {
    latestAdvancedFilterRef.current = advancedFilter;
  }, [advancedFilter]);

  useEffect(() => {
    latestActiveCustomProcessFilterIdRef.current = activeCustomProcessFilterId;
  }, [activeCustomProcessFilterId]);

  useEffect(() => {
    latestCustomProcessPresetsRef.current = customProcessFilterPresets;
  }, [customProcessFilterPresets]);

  async function loadProcessFilterPresets(): Promise<void> {
    const generation = ++processPresetLoadGenerationRef.current;
    setProcessPresetReady(false);
    setProcessPresetLoading(true);
    try {
      const presets = await processPresetStoreRef.current!.load();
      if (!processPresetMountedRef.current || generation !== processPresetLoadGenerationRef.current) return;
      latestCustomProcessPresetsRef.current = presets;
      setCustomProcessFilterPresets(presets);
      setActiveCustomProcessFilterId((id) => id !== null && !presets.some((preset) => preset.id === id) ? null : id);
      setProcessPresetReady(true);
      setProcessPresetError("");
    } catch (err) {
      if (!processPresetMountedRef.current || generation !== processPresetLoadGenerationRef.current) return;
      const message = (err as Error).message || "加载进程筛选预设失败";
      setProcessPresetError(message);
      setError(message);
    } finally {
      if (processPresetMountedRef.current && generation === processPresetLoadGenerationRef.current) {
        setProcessPresetLoading(false);
      }
    }
  }

  useEffect(() => {
    processPresetMountedRef.current = true;
    void loadProcessFilterPresets();
    return () => {
      processPresetMountedRef.current = false;
      processPresetLoadGenerationRef.current += 1;
      processPresetEditorGenerationRef.current += 1;
    };
  }, []);

  useLayoutEffect(() => {
    latestProcessFilterPayloadRef.current = activeProcessFilterPayload;
  }, [activeProcessFilterPayload]);

  useEffect(() => {
    if (!baseFilters.some((x) => getFilterKey(x) === category)) {
      setCategory(baseFilters[0] ? getFilterKey(baseFilters[0]) : "all");
    }
  }, [baseFilters, category]);

  useEffect(() => {
    initialLoadedRef.current = initialLoaded;
  }, [initialLoaded]);

  useEffect(() => {
    itemsLengthRef.current = items.length;
  }, [items.length]);

  useEffect(() => {
    if (!isClipboardRoute) {
      return;
    }
    const handleGlobalSelectAll = (event: globalThis.KeyboardEvent): void => {
      if (isComposingKeyboardEvent(event)) return;
      const isCtrl = event.ctrlKey || event.metaKey;
      if (!isCtrl || (event.key !== "a" && event.key !== "A")) {
        return;
      }

      const target = event.target as Node | null;
      if (appRef.current && target && !appRef.current.contains(target)) {
        return;
      }

      if (isEditableTextKeyboardTarget(event.target)) {
        return;
      }

      event.preventDefault();
      event.stopPropagation();
      if (visibleItems.length > 0) {
        setSelectedIds(visibleItems.map((x) => x.id));
        if (activeIndex < 0) {
          setActiveIndex(0);
        }
        if (anchorIndex < 0) {
          setAnchorIndex(0);
        }
      }
    };

    window.addEventListener("keydown", handleGlobalSelectAll, true);
    return () => {
      window.removeEventListener("keydown", handleGlobalSelectAll, true);
    };
  }, [visibleItems, activeIndex, anchorIndex, isClipboardRoute]);

  useEffect(() => {
    if (!isClipboardRoute) {
      return;
    }
    // Keep keyboard navigation available even when user clicks blank areas.
    const timer = window.setTimeout(() => {
      appRef.current?.focus();
    }, 0);
    return () => window.clearTimeout(timer);
  }, [isClipboardRoute]);

  useEffect(() => {
    if (!isClipboardRoute) {
      return;
    }
    const handleGlobalNavigation = (event: globalThis.KeyboardEvent): void => {
      if (isComposingKeyboardEvent(event)) return;
      const appElement = appRef.current;
      const targetNode = event.target as Node | null;
      const activeElement = document.activeElement;
      const targetIsDocumentRoot = targetNode === document.body || targetNode === document.documentElement;
      const inAppScope = !!appElement
        && (
          (targetNode && appElement.contains(targetNode))
          || (activeElement && appElement.contains(activeElement))
          || targetIsDocumentRoot
        );
      if (!inAppScope) {
        return;
      }

      if (isEditableTextKeyboardTarget(event.target)) {
        return;
      }

      if (!isArrowNavigationKey(event.key)) {
        return;
      }
      if (hasArrowNavigationShortcutBlockingModifiers(event)) {
        return;
      }
      if (skipClipArrowNavigationRef.current) {
        return;
      }

      const handled = handleArrowNavigation(event.key, event.shiftKey);
      if (!handled) {
        return;
      }

      event.preventDefault();
      event.stopPropagation();
    };

    window.addEventListener("keydown", handleGlobalNavigation, true);
    return () => {
      window.removeEventListener("keydown", handleGlobalNavigation, true);
    };
  }, [baseFilters, category, activeIndex, anchorIndex, visibleItems.length, isClipboardRoute]);

  useEffect(() => {
    if (!isClipboardRoute) {
      return;
    }
    const handleSearchFocusAndDigitPaste = (event: globalThis.KeyboardEvent): void => {
      if (isComposingKeyboardEvent(event)) return;
      const appElement = appRef.current;
      const targetNode = event.target as Node | null;
      const activeElement = document.activeElement;
      const targetIsDocumentRoot = targetNode === document.body || targetNode === document.documentElement;
      const inAppScope = !!appElement
        && (
          (targetNode && appElement.contains(targetNode))
          || (activeElement && appElement.contains(activeElement))
          || targetIsDocumentRoot
        );
      if (!inAppScope) {
        return;
      }

      if (isEditableTextKeyboardTarget(event.target)) {
        return;
      }

      if (event.repeat) {
        return;
      }

      if (hasArrowNavigationShortcutBlockingModifiers(event)) {
        return;
      }

      if (skipClipArrowNavigationRef.current) {
        return;
      }

      if (clipInlineEditOpenForHostRef.current) {
        return;
      }

      if (!usingNumberKeyToPasteRef.current) {
        return;
      }

      const digit = parseDigitFromKeyboardEvent(event);
      if (digit === null) {
        return;
      }

      event.preventDefault();
      event.stopPropagation();
      const api = (window as Window & { __clipHostFakeFocusSearch?: { pasteByVisibleSlot?: (n: number) => void } }).__clipHostFakeFocusSearch;
      api?.pasteByVisibleSlot?.(digit);
    };

    window.addEventListener("keydown", handleSearchFocusAndDigitPaste, true);
    return () => {
      window.removeEventListener("keydown", handleSearchFocusAndDigitPaste, true);
    };
  }, [isClipboardRoute]);

  useEffect(() => {
    // Do not wait for createWebSession / realtime hub: C# search only needs a non-empty id.
    ensureClipWebSessionId();
    setListBootstrapReady(true);
    let cancelled = false;
    const applyInitialConfig = beginConfigRead();

    void (async () => {
      try {
        const [filterViewResult, configResult, pinOverlayResult] = await Promise.all([
          clipApi.getFilterView().catch(() => null),
          clipApi.getConfig().catch(() => null),
          clipApi.getPinOverlayStatus().catch(() => ({
            snipasteAvailable: false,
            pixPinAvailable: false
          }))
        ]);

        if (cancelled) {
          return;
        }

        const separatePinned = configResult?.clipListSeparatePinnedUi === true;

        if (configResult) {
          applyInitialConfig(configResult);
        }

        setPinOverlayStatus(
          pinOverlayResult ?? { snipasteAvailable: false, pixPinAvailable: false }
        );

        const nextAdvancedFilter: AdvancedFilterState | null = filterViewResult
          ? {
              sortType: filterViewResult.sortType === 1 ? 1 : 0,
              usageFilter: filterViewResult.usageFilter ?? 0,
              createTimeFilter: filterViewResult.createTimeFilter ?? 0,
              createTimeFilterStart: (filterViewResult.createTimeFilterStart || "").slice(0, 10),
              createTimeFilterEnd: (filterViewResult.createTimeFilterEnd || "").slice(0, 10),
              createTimeFilterDate: (filterViewResult.createTimeFilterDate || "").slice(0, 10)
            }
          : configResult
            ? {
                ...DEFAULT_ADVANCED_FILTER,
                sortType: configResult.autoSortAfterPaste === true ? 1 : 0
              }
            : null;

        const remoteFilters = filterViewResult?.items ?? [];
        if (remoteFilters.length > 0) {
          setFilterItems(remoteFilters);
          const allBaseFilters = buildBaseFiltersWithOptionalPinned(remoteFilters, separatePinned);
          setCategory((current) =>
            allBaseFilters.some((x) => getFilterKey(x) === current)
              ? current
              : getFilterKey(allBaseFilters[0]!)
          );
        } else {
          setFilterItems(defaultFilterItems);
          const allBaseFilters = buildBaseFiltersWithOptionalPinned(defaultFilterItems, separatePinned);
          setCategory(getFilterKey(allBaseFilters[0]!));
        }
        if (nextAdvancedFilter) {
          setAdvancedFilter(nextAdvancedFilter);
        }
      } catch {
        // Fall through — allow list load with local defaults.
      }
    })();

    return () => {
      cancelled = true;
    };
  }, []);

  const clearClipboardFiltersWhileHide = useCallback(() => {
    setQuery("");
    setAdvancedFilter(DEFAULT_ADVANCED_FILTER);
    setActiveCustomProcessFilterId(null);
    const bases = buildBaseFilters(filterItems.length > 0 ? filterItems : defaultFilterItems);
    if (bases[0]) {
      setCategory(getFilterKey(bases[0]));
    }
    setFilterPopupOpen(false);
  }, [filterItems]);

  useEffect(() => {
    return subscribeClipHostClearFilters(() => clearClipboardFiltersWhileHide());
  }, [clearClipboardFiltersWhileHide]);

  useEffect(() => {
    const onTabsChanged = (): void => {
      void clipApi.getFilterView().then((next) => {
        const nextItems = next.items.length > 0 ? next.items : defaultFilterItems;
        setFilterItems(nextItems);
        const nextBases = buildBaseFiltersWithOptionalPinned(
          nextItems,
          latestSeparatePinnedRef.current
        );
        setCategory((current) => {
          if (nextBases.some((item) => getFilterKey(item) === current)) {
            return current;
          }
          return getFilterKey(nextBases[0] ?? nextItems[0]!);
        });
        setFilterTabsEpoch((n) => n + 1);
      }).catch(() => undefined);
    };
    window.addEventListener(CEA_CLIP_FILTER_TABS_CHANGED, onTabsChanged);
    return () => window.removeEventListener(CEA_CLIP_FILTER_TABS_CHANGED, onTabsChanged);
  }, []);

  useEffect(() => {
    if (!listBootstrapReady) {
      return;
    }
    // Deps still use `debouncedQuery` so we do not refetch on every keystroke.
    const warmPreferTake = warmRemountPreferTakeRef.current;
    warmRemountPreferTakeRef.current = null;
    void loadList(query, category, separatePinnedUi, advancedFilter, {
      preferTake: warmPreferTake ?? undefined
    });
  }, [debouncedQuery, category, separatePinnedUi, advancedFilter, listBootstrapReady, activeProcessFilterPayload, filterTabsEpoch]);

  /** Host WebView recovery / sleep resume → force full list reload (cea-action-issues#37). */
  useEffect(() => {
    const onResume = (): void => {
      if (!listBootstrapReady) {
        return;
      }
      void loadList(query, category, separatePinnedUi, advancedFilter, {
        skipSignatureCheck: true,
        projection: "full"
      });
    };
    window.addEventListener("clip-host-webview-resume", onResume);
    return () => {
      window.removeEventListener("clip-host-webview-resume", onResume);
    };
  }, [listBootstrapReady, query, category, separatePinnedUi, advancedFilter]);

  useEffect(() => {
    let hub: ClipRealtimeConnection | null = null;
    let wsFallback: WsClient | null = null;
    const wsUnsubscribes: Array<() => void> = [];
    let holdingSession = false;
    let cancelled = false;
    let retryTimer: number | null = null;

    if (devPortReloadToken > 0) {
      clearClipboardListCache();
    }

    const applyRealtimeStatus = (isConnected: boolean): void => {
      if (cancelled) {
        return;
      }
      setWsConnected(isConnected);
      setConnected(isConnected || initialLoadedRef.current);
    };

    void (async () => {
      try {
        const sessionId = await acquireSharedClipWebSession();
        holdingSession = true;
        if (cancelled) {
          releaseSharedClipWebSession();
          holdingSession = false;
          return;
        }

        const onForegroundProcessPush = (): void => {
          if (
            !customPresetUsesForegroundToken(
              latestCustomProcessPresetsRef.current,
              latestActiveCustomProcessFilterIdRef.current
            )
          ) {
            return;
          }
          void triggerRealtimeRefresh();
        };

        hub = createClipRealtimeConnection(sessionId, {
          onClipChanged: (payload?: ClipChangedEventPayload) => {
            // Invalidate even when refreshes coalesce: an older detail GET
            // must not overwrite this delta in the shared SourceCache.
            listRequestSeqRef.current += 1;
            if (payload?.usedId) {
              // An idsMatch refresh would otherwise reuse the pre-paste timestamp.
              removeClipSourceIds([payload.usedId]);
            }
            if (payload?.op === "delta") {
              if (payload.items?.length) {
                upsertClipSourceItems(payload.items);
              }
              if (payload.ids?.length) {
                removeClipSourceIds(payload.ids);
              }
            }
            void triggerRealtimeRefresh();
          },
          onForegroundProcessChanged: onForegroundProcessPush
        });
        hub.onreconnecting(() => {
          applyRealtimeStatus(false);
        });
        hub.onreconnected(() => {
          applyRealtimeStatus(true);
        });
        hub.onclose(() => {
          applyRealtimeStatus(false);
        });

        try {
          await hub.start();
          if (cancelled) {
            await hub.stop().catch(() => undefined);
            return;
          }
          applyRealtimeStatus(true);
          setSessionReady(true);
        } catch {
          await hub.stop().catch(() => undefined);
          hub = null;
          if (cancelled) {
            return;
          }

          wsFallback = new WsClient();
          wsUnsubscribes.push(
            wsFallback.onMessage((message) => {
              if (message.type === "Event" && message.action === "clip.changed") {
                void triggerRealtimeRefresh();
              }
            })
          );
          wsUnsubscribes.push(wsFallback.onStatusChange(applyRealtimeStatus));
          wsFallback.connect(sessionId);
          setSessionReady(true);
        }
      } catch (err) {
        if (!cancelled) {
          setError((err as Error).message);
          setConnected(false);
          retryTimer = window.setTimeout(() => {
            setRealtimeEpoch((n) => n + 1);
          }, 800);
        }
      } finally {
        if (!cancelled) {
          // Defer one turn so applyRealtimeStatus / WS onopen can run before we show pessimistic disconnected copy.
          queueMicrotask(() => {
            if (!cancelled) {
              setConnectionUiSettled(true);
            }
          });
        }
      }
    })();

    return () => {
      cancelled = true;
      if (retryTimer !== null) {
        window.clearTimeout(retryTimer);
      }
      setConnectionUiSettled(false);
      if (clearDisplayErrorTimerRef.current !== null) {
        window.clearTimeout(clearDisplayErrorTimerRef.current);
        clearDisplayErrorTimerRef.current = null;
      }
      for (const u of wsUnsubscribes) {
        u();
      }
      wsFallback?.dispose();
      if (hub !== null) {
        void hub.stop();
      }
      refreshInFlightRef.current = false;
      refreshPendingRef.current = false;
      listRequestSeqRef.current += 1;
      setSessionReady(false);
      if (holdingSession) {
        releaseSharedClipWebSession();
        holdingSession = false;
      }
    };
  }, [devPortReloadToken, realtimeEpoch]);

  useEffect(() => {
    const listNeedsRetry = !initialLoaded || items.length === 0 || !!error;
    if (wsConnected && !listNeedsRetry) {
      return;
    }

    if (listNeedsRetry && listBootstrapReady) {
      ensureClipWebSessionId();
      void loadList(
        latestQueryRef.current,
        latestCategoryRef.current,
        latestSeparatePinnedRef.current,
        latestAdvancedFilterRef.current,
        {
          preferTake: itemsLengthRef.current,
          skipSignatureCheck: true,
          projection: "full"
        }
      );
    }

    // Connected and loaded, just an empty view (filter tab / search with no hits): new clips
    // arrive via clipChanged push, so only retry briefly instead of re-querying forever.
    const emptyViewOnly = wsConnected && initialLoaded && !error;
    let emptyViewPollsLeft = emptyListMaxPolls;
    const pollInterval = document.visibilityState === "visible" ? disconnectedPollMs : hiddenPollMs;
    const timer = window.setInterval(() => {
      if (emptyViewOnly && --emptyViewPollsLeft < 0) {
        window.clearInterval(timer);
        return;
      }
      if (!getClipSessionId()) {
        resetHungClipWebSessionCreate();
        ensureClipWebSessionId();
      }
      if (
        listFetchInFlightRef.current !== 0 &&
        performance.now() - listFetchStartedAtRef.current > 9000
      ) {
        listRequestSeqRef.current += 1;
        listFetchInFlightRef.current = 0;
        setError("无法连接 EaClip RPC");
      }
      if (!listBootstrapReady || listFetchInFlightRef.current !== 0) {
        return;
      }
      void loadList(
        latestQueryRef.current,
        latestCategoryRef.current,
        latestSeparatePinnedRef.current,
        latestAdvancedFilterRef.current,
        {
          preferTake: itemsLengthRef.current,
          skipSignatureCheck: itemsLengthRef.current === 0,
          projection: "full"
        }
      );
    }, pollInterval);

    return () => window.clearInterval(timer);
  }, [wsConnected, listBootstrapReady, initialLoaded, error, items.length]);

  useEffect(() => {
    if (!isTauriClipHost()) {
      return;
    }
    const timer = window.setTimeout(() => {
      if (itemsLengthRef.current > 0) {
        return;
      }
      ensureClipWebSessionId();
      listFetchInFlightRef.current = 0;
      void loadList(
        latestQueryRef.current,
        latestCategoryRef.current,
        latestSeparatePinnedRef.current,
        latestAdvancedFilterRef.current,
        { skipSignatureCheck: true, projection: "full" }
      );
    }, 1500);
    return () => window.clearTimeout(timer);
  }, []);

  useEffect(() => {
    if (!autoSelectFirstOnCategoryChangeRef.current) {
      return;
    }
    autoSelectFirstOnCategoryChangeRef.current = false;
    if (visibleItems.length === 0) {
      setSelectedIds([]);
      setActiveIndex(-1);
      setAnchorIndex(-1);
      return;
    }
    selectSingle(0);
  }, [visibleItems]);

  useEffect(() => {
    if (visibleItems.length === 0) {
      setActiveIndex(-1);
      setAnchorIndex(-1);
      setSelectedIds([]);
      return;
    }

    if (activeIndex < 0 || activeIndex >= visibleItems.length) {
      setActiveIndex(0);
    }
    if (anchorIndex < 0 || anchorIndex >= visibleItems.length) {
      setAnchorIndex(Math.max(0, Math.min(activeIndex, visibleItems.length - 1)));
    }
  }, [visibleItems, activeIndex, anchorIndex]);

  useEffect(() => {
    bumpListInteraction();
    const onVisibilityChange = (): void => {
      if (document.visibilityState === "hidden") {
        listHiddenAtRef.current = performance.now();
        return;
      }
      const hiddenAt = listHiddenAtRef.current;
      listHiddenAtRef.current = null;
      if (hiddenAt != null && performance.now() - hiddenAt >= listIdleResetMs) {
        deselectAllAndScrollToTop();
      }
      bumpListInteraction();
    };
    document.addEventListener("visibilitychange", onVisibilityChange);
    return () => {
      document.removeEventListener("visibilitychange", onVisibilityChange);
      if (listIdleResetTimerRef.current !== null) {
        window.clearTimeout(listIdleResetTimerRef.current);
        listIdleResetTimerRef.current = null;
      }
    };
  }, [listIdleResetMs]);

  // Only follow keyboard focus; do not depend on list length — appending pages would scroll item 0 into view.
  useEffect(() => {
    if (activeIndex < 0) {
      return;
    }
    const listElement = listRef.current;
    if (!listElement) {
      return;
    }
    const activeElement = listElement.querySelector<HTMLLIElement>("li.item-active");
    activeElement?.scrollIntoView({ block: "nearest" });
  }, [activeIndex]);

  function resolveRequestFilter(
    currentCategory: ClipCategory,
    currentSeparatePinnedUi: boolean
  ): ClipFilterItemDto | null {
    if (currentSeparatePinnedUi && isPinnedOnlyTabCategory(currentCategory)) {
      return pinnedOnlyTabFilter;
    }

    const currentBaseFilters = latestBaseFiltersRef.current;
    const selectedBaseFilter =
      currentBaseFilters.find((x) => getFilterKey(x) === currentCategory)
      ?? currentBaseFilters[0]
      ?? null;
    if (!selectedBaseFilter) {
      return null;
    }

    const pinnedTab = isPinnedOnlyTabFilter(selectedBaseFilter);
    const resolvedType = pinnedTab ? "star" : getBaseType(selectedBaseFilter.type);
    const starTypeForAdvanced = !currentSeparatePinnedUi
      ? 0
      : pinnedTab
        ? 0
        : 2;

    return {
      ...selectedBaseFilter,
      type: resolvedType,
      starType: starTypeForAdvanced
    };
  }

  function buildAdvancedPayload(currentAdvanced: AdvancedFilterState): ClipListAdvancedFilterDto {
    return {
      sortType: currentAdvanced.sortType,
      usageFilter: currentAdvanced.usageFilter,
      createTimeFilter: currentAdvanced.createTimeFilter,
      createTimeFilterStart: currentAdvanced.createTimeFilterStart || undefined,
      createTimeFilterEnd: currentAdvanced.createTimeFilterEnd || undefined,
      createTimeFilterDate: currentAdvanced.createTimeFilterDate || undefined
    };
  }

  async function persistAutoSortAfterPaste(enabled: boolean): Promise<void> {
    try {
      const c = await clipApi.getConfig();
      await clipApi.updateConfig({ ...c, autoSortAfterPaste: enabled });
    } catch (err) {
      setError((err as Error).message);
      try {
        const cfg = await clipApi.getConfig();
        setAdvancedFilter((prev) => ({
          ...prev,
          sortType: cfg.autoSortAfterPaste === true ? 1 : 0
        }));
      } catch {
        setAdvancedFilter((prev) => ({
          ...prev,
          sortType: 0
        }));
      }
    }
  }

  function setAutoSortAfterPaste(enabled: boolean): void {
    const sortType = enabled ? 1 : 0;
    setAdvancedFilter((prev) => ({
      ...prev,
      sortType
    }));
    void persistAutoSortAfterPaste(enabled);
  }

  function resetAdvancedFilter(): void {
    setAdvancedFilter({ ...DEFAULT_ADVANCED_FILTER });
    void persistAutoSortAfterPaste(false);
  }

  async function persistProcessFilterPresets(next: CustomProcessFilterPreset[]): Promise<boolean> {
    if (processPresetBusyRef.current || !processPresetReady) return false;
    processPresetBusyRef.current = true;
    setProcessPresetSaving(true);
    try {
      const saved = await processPresetStoreRef.current!.save(next);
      if (!processPresetMountedRef.current) return false;
      latestCustomProcessPresetsRef.current = saved;
      setCustomProcessFilterPresets(saved);
      setProcessPresetError("");
      return true;
    } catch (err) {
      if (!processPresetMountedRef.current) return false;
      const message = (err as Error).message || "保存进程筛选预设失败";
      setProcessPresetReady(false);
      setProcessPresetError(message);
      setError(message);
      return false;
    } finally {
      processPresetBusyRef.current = false;
      if (processPresetMountedRef.current) setProcessPresetSaving(false);
    }
  }

  async function removeCustomProcessFilterPreset(id: string): Promise<void> {
    if (await persistProcessFilterPresets(latestCustomProcessPresetsRef.current.filter((preset) => preset.id !== id))) {
      setPresetRenameId((cur) => (cur === id ? null : cur));
      setActiveCustomProcessFilterId((cur) => (cur === id ? null : cur));
    }
  }

  function beginPresetRename(preset: CustomProcessFilterPreset): void {
    if (presetRenameIdRef.current === preset.id) {
      return;
    }
    if (presetRenameIdRef.current != null) {
      cancelPresetRename();
    }
    setPresetRenameId(preset.id);
    setPresetRenameDraft(getProcessFilterPresetDisplayLabel(preset));
  }

  async function commitPresetRename(): Promise<void> {
    if (processPresetBusyRef.current || !processPresetReady) return;
    const id = presetRenameIdRef.current;
    if (id == null) {
      return;
    }
    const draft = presetRenameDraftRef.current;
    const generation = processPresetEditorGenerationRef.current;
    const trimmed = draft.trim();
    const prev = latestCustomProcessPresetsRef.current;
    const idx = prev.findIndex((preset) => preset.id === id);
    if (idx < 0) return;
    const preset = prev[idx]!;
    const autoTitle = buildAutoProcessFilterTitle(preset.includeExeNames);
    const displayName = trimmed.length === 0 || trimmed === autoTitle ? "" : trimmed;
    const next = [...prev];
    next[idx] = { ...preset, displayName };
    if (displayName !== preset.displayName && !await persistProcessFilterPresets(next)) return;
    if (processPresetMountedRef.current && generation === processPresetEditorGenerationRef.current &&
      presetRenameIdRef.current === id && presetRenameDraftRef.current === draft) {
      setPresetRenameId(null);
      setPresetRenameDraft("");
    }
  }

  function cancelPresetRename(): void {
    setPresetRenameId(null);
    setPresetRenameDraft("");
  }

  function closeProcessFilterEditor(): void {
    processPresetEditorGenerationRef.current += 1;
    cancelPresetRename();
    setProcessFilterEditorOpen(false);
  }

  useEffect(() => {
    if (presetRenameId == null) {
      setPresetRenameDraft("");
    }
  }, [presetRenameId]);

  async function openProcessFilterEditor(): Promise<void> {
    if (processPresetBusyRef.current) return;
    const generation = ++processPresetEditorGenerationRef.current;
    cancelPresetRename();
    setProcessCatalogLoadError("");
    setEditorDisplayName("");
    setEditorSelectedExes(new Set());
    setEditorIncludeForeground(false);
    processPresetPendingAddRef.current = null;
    setProcessFilterEditorOpen(true);
    void loadProcessFilterPresets();
    try {
      const rows = await clipApi.getSourceProcesses();
      if (!processPresetMountedRef.current || generation !== processPresetEditorGenerationRef.current) return;
      setProcessCatalog(rows);
    } catch (err) {
      if (!processPresetMountedRef.current || generation !== processPresetEditorGenerationRef.current) return;
      setProcessCatalog([]);
      setProcessCatalogLoadError((err as Error).message);
    }
  }

  function openFilterTabsEditor(): void {
    const tabs = buildBaseFilters(filterItems.length > 0 ? filterItems : defaultFilterItems);
    setFilterTabsEditorValue(serializeClipFilterTabs(tabs));
    setFilterTabsEditorError("");
    setFilterTabsEditorOpen(true);
  }

  function closeFilterTabsEditor(): void {
    if (filterTabsEditorSaving) {
      return;
    }
    setFilterTabsEditorOpen(false);
    setFilterTabsEditorError("");
  }

  async function saveFilterTabsEditor(): Promise<void> {
    setFilterTabsEditorSaving(true);
    setFilterTabsEditorError("");
    try {
      await clipApi.updateConfigForm("clip", {
        values: { [CLIP_FILTER_ITEMS_FORM_KEY]: filterTabsEditorValue }
      });
      dispatchClipFilterTabsChanged();
      setFilterTabsEditorOpen(false);
    } catch (err) {
      setFilterTabsEditorError((err as Error).message || "保存分类标签失败");
    } finally {
      setFilterTabsEditorSaving(false);
    }
  }

  async function saveProcessFilterPreset(): Promise<void> {
    const generation = processPresetEditorGenerationRef.current;
    const draft = processPresetAddDraftRef.current;
    const name = editorDisplayName.trim();
    const names: string[] = [];
    for (const exe of editorSelectedExes) {
      names.push(exe);
    }
    if (editorIncludeForeground) {
      names.push("foreground");
    }
    if (names.length === 0) {
      return;
    }
    if (processPresetPendingAddRef.current?.draft !== draft) {
      processPresetPendingAddRef.current = { draft, id: newPresetId() };
    }
    const preset: CustomProcessFilterPreset = {
      id: processPresetPendingAddRef.current.id,
      displayName: name,
      includeExeNames: names
    };
    const previous = latestCustomProcessPresetsRef.current;
    const next = previous.some((row) => row.id === preset.id)
      ? previous.map((row) => row.id === preset.id ? preset : row)
      : [...previous, preset];
    if (!await persistProcessFilterPresets(next)) return;
    processPresetPendingAddRef.current = null;
    if (generation !== processPresetEditorGenerationRef.current || draft !== processPresetAddDraftRef.current) return;
    setActiveCustomProcessFilterId(preset.id);
    closeProcessFilterEditor();
  }

  function toggleEditorExe(exeName: string): void {
    setEditorSelectedExes((prev) => {
      const next = new Set(prev);
      if (next.has(exeName)) {
        next.delete(exeName);
      } else {
        next.add(exeName);
      }
      return next;
    });
  }

  async function loadList(
    currentQuery: string,
    currentCategory: ClipCategory,
    currentSeparatePinnedUi: boolean,
    currentAdvanced: AdvancedFilterState,
    options?: { preferTake?: number; skipSignatureCheck?: boolean; projection?: "full" | "idsMatch" }
  ): Promise<void> {
    ensureClipWebSessionId();
    const mySeq = ++listRequestSeqRef.current;
    listFetchInFlightRef.current = mySeq;
    listFetchStartedAtRef.current = performance.now();
    try {
      setLoadingMore(false);
      loadingMoreRef.current = false;
      const take =
        options?.preferTake != null
          ? Math.min(500, Math.max(pageSize, options.preferTake))
          : pageSize;
      const selectedFilterItem = resolveRequestFilter(currentCategory, currentSeparatePinnedUi);
      const projection =
        options?.projection
        ?? (initialLoadedRef.current && itemsLengthRef.current > 0 ? "idsMatch" : "full");
      const page = await clipApi.list(
        currentQuery,
        selectedFilterItem?.type ?? "all",
        0,
        take,
        selectedFilterItem,
        buildAdvancedPayload(currentAdvanced),
        latestProcessFilterPayloadRef.current,
        projection
      );
      // Empty is a valid filtered result; never retry with the filters removed.
      if (mySeq !== listRequestSeqRef.current) {
        return;
      }
      const pageItems = await materializeClipListFromResponse(page, (ids) =>
        clipApi.getClipItemsByIds(ids),
        () => mySeq === listRequestSeqRef.current
      );
      if (mySeq !== listRequestSeqRef.current) {
        return;
      }
      const pageTotal = page?.total ?? 0;
      const nextSignature = pageItems.map(clipItemDtoListFingerprint).join("\n");
      if (options?.skipSignatureCheck || itemsSignatureRef.current !== nextSignature) {
        itemsSignatureRef.current = nextSignature;
        setItems(pageItems);
      }
      setTotal((prev) => (prev === pageTotal ? prev : pageTotal));
      const nextHasMore = page?.hasMore ?? pageItems.length < pageTotal;
      setHasMore((prev) => (prev === nextHasMore ? prev : nextHasMore));
      setError("");
      setConnected(true);
      setInitialLoaded(true);
      writeClipboardListCache({
        items: pageItems,
        total: pageTotal,
        hasMore: nextHasMore,
        query: currentQuery,
        category: currentCategory,
        advancedFilter: { ...currentAdvanced },
        filterItems,
        itemsSignature: nextSignature,
        activeCustomProcessFilterId: latestActiveCustomProcessFilterIdRef.current,
        selectedIds: selectedIdsForHostRef.current,
        activeIndex,
        anchorIndex
      });
      syncListScrollGuardAfterLayout(160);
    } catch (err) {
      if (mySeq !== listRequestSeqRef.current) {
        return;
      }
      setError((err as Error).message);
      setConnected(wsConnected);
    } finally {
      if (listFetchInFlightRef.current === mySeq) {
        listFetchInFlightRef.current = 0;
      }
    }
  }

  async function triggerRealtimeRefresh(): Promise<void> {
    if (
      refreshInFlightRef.current &&
      performance.now() - refreshStartedAtRef.current < staleRefreshTakeoverMs
    ) {
      refreshPendingRef.current = true;
      return;
    }

    refreshInFlightRef.current = true;
    refreshStartedAtRef.current = performance.now();
    try {
      await loadList(
        latestQueryRef.current,
        latestCategoryRef.current,
        latestSeparatePinnedRef.current,
        latestAdvancedFilterRef.current,
        {
          preferTake: Math.max(pageSize, itemsLengthRef.current),
          skipSignatureCheck: true,
          projection: itemsLengthRef.current > 0 ? "idsMatch" : "full"
        }
      );
    } finally {
      refreshInFlightRef.current = false;
      if (refreshPendingRef.current) {
        refreshPendingRef.current = false;
        void triggerRealtimeRefresh();
      }
    }
  }

  async function loadMore(
    currentQuery: string,
    currentCategory: ClipCategory,
    currentSeparatePinnedUi: boolean,
    currentAdvanced: AdvancedFilterState
  ): Promise<void> {
    if (loadingMoreRef.current) {
      return;
    }
    const currentSkip = items.length;
    if (total > 0 && currentSkip >= total) {
      setHasMore(false);
      return;
    }

    loadingMoreRef.current = true;
    setLoadingMore(true);
    const seqWhenStarted = listRequestSeqRef.current;
    try {
      const selectedFilterItem = resolveRequestFilter(currentCategory, currentSeparatePinnedUi);
      const projection = "full";
      const page = await clipApi.list(
        currentQuery,
        selectedFilterItem?.type ?? "all",
        currentSkip,
        pageSize,
        selectedFilterItem,
        buildAdvancedPayload(currentAdvanced),
        latestProcessFilterPayloadRef.current,
        projection
      );
      if (seqWhenStarted !== listRequestSeqRef.current) {
        return;
      }
      const pageItems = await materializeClipListFromResponse(page, (ids) =>
        clipApi.getClipItemsByIds(ids),
        () => seqWhenStarted === listRequestSeqRef.current
      );
      if (seqWhenStarted !== listRequestSeqRef.current) {
        return;
      }
      let mergedItems: ClipItemDto[] | null = null;
      if (pageItems.length > 0) {
        setItems((prev) => {
          mergedItems = [...prev, ...pageItems];
          return mergedItems;
        });
      }
      const pageTotal = page?.total ?? total;
      const effectiveNextSkip = page?.nextSkip ?? currentSkip + pageItems.length;
      const nextHasMore = page?.hasMore ?? effectiveNextSkip < pageTotal;
      setTotal(pageTotal);
      setHasMore(nextHasMore);
      const cachedItems = mergedItems ?? items;
      const nextSignature = cachedItems.map(clipItemDtoListFingerprint).join("\n");
      itemsSignatureRef.current = nextSignature;
      writeClipboardListCache({
        items: cachedItems,
        total: pageTotal,
        hasMore: nextHasMore,
        query: currentQuery,
        category: currentCategory,
        advancedFilter: { ...currentAdvanced },
        filterItems,
        itemsSignature: nextSignature,
        activeCustomProcessFilterId: latestActiveCustomProcessFilterIdRef.current,
        selectedIds: selectedIdsForHostRef.current,
        activeIndex,
        anchorIndex
      });
    } catch (err) {
      setError((err as Error).message);
    } finally {
      loadingMoreRef.current = false;
      setLoadingMore(false);
      syncListScrollGuardAfterLayout(280);
    }
  }

  /** After list height / scroll position changes from data loads, ignore spurious scroll events briefly. */
  function syncListScrollGuardAfterLayout(ignoreMs: number): void {
    requestAnimationFrame(() => {
      requestAnimationFrame(() => {
        const el = listRef.current;
        if (el) {
          lastListScrollTopRef.current = el.scrollTop;
          syncScrollToTopButtonVisibility(el);
        }
        ignoreScrollLoadUntilRef.current = performance.now() + ignoreMs;
      });
    });
  }

  async function invoke(action: () => Promise<void>): Promise<void> {
    try {
      setError("");
      await action();
    } catch (err) {
      setError((err as Error).message);
    }
  }

  async function refreshAfterMutation(): Promise<void> {
    await loadList(query, category, separatePinnedUi, advancedFilter);
  }

  useEffect(() => {
    if (!filterPopupOpen) {
      return;
    }
    const onPointerDown = (event: globalThis.MouseEvent): void => {
      const target = event.target as Node | null;
      if (isWithinClipPortalOverlay(target)) {
        return;
      }
      if (filterPopupRef.current && target && !filterPopupRef.current.contains(target)) {
        setFilterPopupOpen(false);
      }
    };
    const onEscape = (event: globalThis.KeyboardEvent): void => {
      if (isComposingKeyboardEvent(event)) return;
      if (event.key === "Escape") {
        setFilterPopupOpen(false);
      }
    };
    document.addEventListener("mousedown", onPointerDown);
    window.addEventListener("keydown", onEscape);
    return () => {
      document.removeEventListener("mousedown", onPointerDown);
      window.removeEventListener("keydown", onEscape);
    };
  }, [filterPopupOpen]);

  useEffect(() => {
    if (!clearConfirmOpen) {
      return;
    }
    const onEscape = (event: globalThis.KeyboardEvent): void => {
      if (isComposingKeyboardEvent(event)) return;
      if (event.key === "Escape") {
        setClearConfirmOpen(false);
      }
    };
    window.addEventListener("keydown", onEscape);
    return () => {
      window.removeEventListener("keydown", onEscape);
    };
  }, [clearConfirmOpen]);

  useEffect(() => {
    if (!processFilterEditorOpen) {
      return;
    }
    const onEscape = (event: globalThis.KeyboardEvent): void => {
      if (isComposingKeyboardEvent(event)) return;
      if (event.key !== "Escape") {
        return;
      }
      if (presetRenameIdRef.current != null) {
        event.preventDefault();
        cancelPresetRename();
        return;
      }
      closeProcessFilterEditor();
    };
    window.addEventListener("keydown", onEscape);
    return () => {
      window.removeEventListener("keydown", onEscape);
    };
  }, [processFilterEditorOpen]);

  useEffect(() => {
    if (!filterTabsEditorOpen) {
      return;
    }
    const onEscape = (event: globalThis.KeyboardEvent): void => {
      if (isComposingKeyboardEvent(event)) return;
      if (event.key !== "Escape") {
        return;
      }
      event.preventDefault();
      closeFilterTabsEditor();
    };
    window.addEventListener("keydown", onEscape);
    return () => {
      window.removeEventListener("keydown", onEscape);
    };
  }, [filterTabsEditorOpen, filterTabsEditorSaving]);

  useEffect(() => {
    if (!addTextOpen) {
      return;
    }
    const t = window.setTimeout(() => {
      addTextAreaRef.current?.focus();
    }, 0);
    const onEscape = (event: globalThis.KeyboardEvent): void => {
      if (isComposingKeyboardEvent(event)) return;
      if (event.key === "Escape") {
        setAddTextOpen(false);
      }
    };
    window.addEventListener("keydown", onEscape);
    return () => {
      clearTimeout(t);
      window.removeEventListener("keydown", onEscape);
    };
  }, [addTextOpen]);

  useClipContextMenuDismiss(contextMenu, () => setContextMenu(null), contextMenuRef);

  async function openFifoQueuePanel(ids: string[], clientX: number, clientY: number): Promise<void> {
    const isMulti = ids.length > 1;
    try {
      const items = await clipApi.fifoPreview({
        endId: isMulti ? undefined : ids[0],
        ids,
        visibleIds: isMulti ? undefined : visibleItems.map((item) => item.id)
      });
      if (items.length === 0) {
        showToast({ kind: "info", message: "没有可连续粘贴的条目" });
        return;
      }
      setFifoPanel({
        x: clientX,
        y: clientY,
        items,
        startIndex: 0
      });
    } catch (error) {
      showToast({
        kind: "error",
        message: error instanceof Error ? error.message : "无法预览连续粘贴队列"
      });
    }
  }

  async function startFifoPasteFromPanel(): Promise<void> {
    if (!fifoPanel) {
      return;
    }
    const ids = fifoPanel.items.slice(fifoPanel.startIndex).map((item) => item.id);
    setFifoPanel(null);
    if (ids.length === 0) {
      return;
    }
    try {
      await clipApi.fifoArm(ids);
    } catch (error) {
      showToast({
        kind: "error",
        message: error instanceof Error ? error.message : "无法开始连续粘贴"
      });
    }
  }

  async function handlePaste(id: string): Promise<void> {
    await invoke(() => clipApi.multiPaste({
      ids: [id],
      mode: "selection",
      sourceHandle: getExecutionSourceHandle()
    }));
  }

  function handleListItemHoverPrimaryAction(id: string): void {
    const action = getClipListItemHoverPrimaryAction(clipListExecuteMode);
    if (action.kind === "copy") {
      void handleCopy([id]);
      return;
    }
    void handlePaste(id);
  }

  /** Enter: paste current selection like clipboard history window (multi-paste ordered selection). */
  function handleKeyboardPaste(): void {
    if (clipInlineEditOpen) {
      return;
    }
    if (visibleItems.length === 0) {
      return;
    }

    let ids = [...selectedIdsForHostRef.current];
    if (ids.length === 0) {
      const idx = activeIndexForHostRef.current >= 0 ? activeIndexForHostRef.current : 0;
      const row = visibleItems[idx];
      if (!row) {
        return;
      }
      ids = [row.id];
      selectSingle(idx);
    }

    void invoke(() =>
      clipApi.multiPaste({
        ids,
        mode: "selection",
        sourceHandle: getExecutionSourceHandle()
      })
    );
  }

  async function handleTogglePin(id: string): Promise<void> {
    await invoke(() => clipApi.togglePin(id));
    await refreshAfterMutation();
  }

  async function handleFavorite(id: string): Promise<void> {
    try {
      await clipApi.favorite(id);
      showToast({ kind: "success", message: "已收藏" });
    } catch (err) {
      showToast({ kind: "error", message: (err as Error).message || "收藏失败" });
    }
  }

  async function handleDelete(id: string): Promise<void> {
    await invoke(() => clipApi.delete(id));
    await refreshAfterMutation();
  }

  async function handleClearNonTop(): Promise<void> {
    try {
      setError("");
      const result = await clipApi.clearNonTop();
      if (result.itemCount > 0) {
        scheduleDeferredClear(result);
      }
    } catch (err) {
      setError((err as Error).message);
      return;
    }
    await refreshAfterMutation();
  }

  async function handleClearAll(): Promise<void> {
    try {
      setError("");
      const result = await clipApi.clearAll();
      if (result.itemCount > 0) {
        scheduleDeferredClear(result);
      }
    } catch (err) {
      setError((err as Error).message);
      return;
    }
    await refreshAfterMutation();
  }

  async function handleUndoDeferredClear(): Promise<void> {
    try {
      setError("");
      await cancelDeferredClear();
    } catch (err) {
      setError((err as Error).message);
      return;
    }
    await refreshAfterMutation();
  }

  async function handleAddTextSubmit(): Promise<void> {
    try {
      setError("");
      await clipApi.addText({ text: addTextDraft, lineByLine: addTextLineByLine });
    } catch (err) {
      setError((err as Error).message);
      return;
    }
    setAddTextOpen(false);
    setAddTextDraft("");
    await refreshAfterMutation();
  }

  async function handleDeleteMany(ids: string[]): Promise<void> {
    if (ids.length === 0) {
      return;
    }
    await invoke(async () => {
      for (const id of ids) {
        await clipApi.delete(id);
      }
    });
    await refreshAfterMutation();
  }

  async function handleFavoriteMany(ids: string[]): Promise<void> {
    if (ids.length === 0) {
      return;
    }
    try {
      for (const id of ids) {
        await clipApi.favorite(id);
      }
      showToast({
        kind: "success",
        message: ids.length === 1 ? "已收藏" : `已收藏 ${ids.length} 项`
      });
    } catch (err) {
      showToast({ kind: "error", message: (err as Error).message || "收藏失败" });
    }
  }

  async function handleLanShareMany(ids: string[]): Promise<void> {
    if (ids.length === 0) {
      return;
    }
    try {
      await lanShareApi.sendClipItems(ids);
      showToast({
        kind: "success",
        message: ids.length === 1 ? "已加入局域网发送队列" : `已将 ${ids.length} 项加入局域网发送队列`
      });
    } catch (err) {
      showToast({ kind: "error", message: (err as Error).message || "局域网发送失败" });
    }
  }

  async function handleTogglePinMany(ids: string[]): Promise<void> {
    if (ids.length === 0) {
      return;
    }
    await invoke(async () => {
      for (const id of ids) {
        await clipApi.togglePin(id);
      }
    });
    await refreshAfterMutation();
  }

  async function handleMultiPaste(
    mode: "selection" | "ascending" | "descending",
    ids: string[] = selectedIdsForHostRef.current
  ): Promise<void> {
    const targets = [...ids];
    await invoke(() => clipApi.multiPaste({ ids: targets, mode, sourceHandle: getExecutionSourceHandle() }));
  }

  async function handlePastePlainText(ids: string[]): Promise<void> {
    if (ids.length === 0) {
      return;
    }
    await invoke(() => clipApi.pastePlainText(ids));
  }

  async function handlePasteStandardText(ids: string[]): Promise<void> {
    if (ids.length === 0) {
      return;
    }
    await invoke(() => clipApi.pasteStandardText(ids));
  }

  async function handleCopy(ids: string[]): Promise<void> {
    if (ids.length === 0) {
      return;
    }
    await invoke(() => clipApi.copy(ids));
  }

  /**
   * Drag-out: ClipHost WebView2 runs native OLE `DoDragDrop` with the same WinForms DataObject as copy (no clipboard).
   * Outside WebView2 (e.g. dev browser), falls back to HTML5 drag: `text/plain` plus JSON on the vendor MIME from
   * `../core/clipListItemDragData` (`CLIP_LIST_ITEM_DRAG_JSON_MIME`).
   */
  function onClipItemDragStart(item: ClipItemDto, event: DragEvent<HTMLLIElement>): void {
    const ids =
      selectedIds.length > 1 && selectedIds.includes(item.id) ? selectedIds : [item.id];
    if (tryBeginOleDragFromClipHost(ids, (error) => setError(error.message))) {
      event.preventDefault();
      return;
    }

    applyClipListItemHtml5DragData(event.dataTransfer, item, ids);
  }

  async function handleCopyAsGif(id: string): Promise<void> {
    await invoke(() => clipApi.copyAsGif(id));
  }

  async function handlePinOverlay(ids: string[], provider: ClipPinOverlayProviderApi): Promise<void> {
    if (ids.length === 0) {
      return;
    }
    await invoke(() => clipApi.pinOverlay({ ids, provider }));
  }

  async function handleSplitLines(id: string): Promise<void> {
    await invoke(() => clipApi.splitLines(id).then(() => undefined));
    await refreshAfterMutation();
  }

  async function handleSplitFiles(id: string): Promise<void> {
    await invoke(() => clipApi.splitFiles(id).then(() => undefined));
    await refreshAfterMutation();
  }

  async function handleReveal(id: string, target: "file" | "folder"): Promise<void> {
    await invoke(() => clipApi.reveal(id, target));
  }

  async function handleOpenClipItemPath(itemId: string, filePath: string): Promise<void> {
    await invoke(() => clipApi.openClipItemPath(itemId, filePath));
  }

  async function handleDistinct(): Promise<void> {
    await invoke(() => clipApi.distinct({
      scope: "all"
    }).then(() => undefined));
    await refreshAfterMutation();
  }

  function clearSelection(): void {
    setSelectedIds([]);
    setAnchorIndex(-1);
    if (visibleItems.length > 0) {
      setActiveIndex(0);
    } else {
      setActiveIndex(-1);
    }
  }

  function scrollListToTop(): void {
    setSelectedIds([]);
    setActiveIndex(-1);
    setAnchorIndex(-1);
    bumpListInteraction();

    const el = listRef.current;
    if (!el) {
      return;
    }
    el.scrollTo({ top: 0, behavior: "smooth" });
    const syncTop = (): void => {
      lastListScrollTopRef.current = el.scrollTop;
      syncScrollToTopButtonVisibility(el);
    };
    syncTop();
    window.setTimeout(syncTop, 320);
  }

  function deselectAllAndScrollToTop(): void {
    scrollListToTop();
  }

  function bumpListInteraction(): void {
    listLastInteractionAtRef.current = performance.now();
    armListIdleResetTimer();
  }

  function armListIdleResetTimer(): void {
    if (listIdleResetTimerRef.current !== null) {
      window.clearTimeout(listIdleResetTimerRef.current);
    }
    listIdleResetTimerRef.current = window.setTimeout(() => {
      listIdleResetTimerRef.current = null;
      if (document.visibilityState !== "visible") {
        armListIdleResetTimer();
        return;
      }
      if (skipClipArrowNavigationRef.current) {
        bumpListInteraction();
        return;
      }
      const idleMs = performance.now() - listLastInteractionAtRef.current;
      if (idleMs < listIdleResetMs) {
        armListIdleResetTimer();
        return;
      }
      deselectAllAndScrollToTop();
    }, listIdleResetMs);
  }

  function toggleClipInlineEdit(): void {
    if (clipInlineEditOpen) {
      setClipInlineEditOpen(false);
      setClipInlineEditItemId(null);
      return;
    }
    const idx = activeIndex >= 0 ? activeIndex : 0;
    const row = visibleItems[idx];
    setClipInlineEditItemId(row?.id ?? null);
    setClipInlineEditOpen(true);
  }

  async function ensureFileInfos(id: string): Promise<void> {
    if (!id || fileInfoMap[id]) {
      return;
    }
    try {
      const fileInfos = await clipApi.files(id);
      setFileInfoMap((prev) => ({ ...prev, [id]: fileInfos ?? [] }));
    } catch {
      // Ignore file info fetch errors.
    }
  }

  useEffect(() => {
    if (!sessionReady) {
      return;
    }
    const timer = window.setTimeout(() => {
      for (const item of visibleItems) {
        if (item.kind === "FileClipItem") {
          void ensureFileInfos(item.id);
        }
      }
      const pending: string[] = [];
      for (const item of visibleItems) {
        if (item.kind === "FileClipItem" || item.kind === "ImageClipItem") {
          continue;
        }
        const line = getSingleLinePathCandidateForListItem(item);
        if (!looksLikeSingleLineProbedLocalPath(line)) {
          continue;
        }
        if (listPathExistenceRef.current[line] !== undefined) {
          continue;
        }
        if (pathExistenceFetchInFlightRef.current.has(line)) {
          continue;
        }
        pending.push(line);
      }
      for (const p of [...new Set(pending)]) {
        pathExistenceFetchInFlightRef.current.add(p);
        void clipApi
          .pathExistence(p)
          .then((r) => {
            pathExistenceFetchInFlightRef.current.delete(p);
            if (!r.ok) {
              return;
            }
            setListPathExistence((prev) => ({ ...prev, [p]: r.exists }));
          })
          .catch(() => {
            pathExistenceFetchInFlightRef.current.delete(p);
          });
      }
    }, 120);
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- batch on visible list; prefetch file rows without hover
  }, [visibleItems, sessionReady]);

  useEffect(() => {
    setImageDisplaySizes((prev) => {
      const entries = Object.entries(imageNaturalById);
      if (entries.length === 0) {
        return prev;
      }
      let changed = false;
      const next = { ...prev };
      const listMaxH = clipListImagePreviewMaxHeightPx;
      for (const [id, natural] of entries) {
        let dispW = natural.w;
        let dispH = natural.h;
        if (dispH > listMaxH) {
          dispH = listMaxH;
          dispW = Math.max(1, Math.round((natural.w * listMaxH) / natural.h));
        }
        const current = prev[id];
        if (!current || current.dispW !== dispW || current.dispH !== dispH) {
          next[id] = { dispW, dispH };
          changed = true;
        }
      }
      return changed ? next : prev;
    });
  }, [clipListImagePreviewMaxHeightPx, imageNaturalById]);

  function handleImageLoaded(
    id: string,
    event: SyntheticEvent<HTMLImageElement>,
    options?: { listMaxHeightPx?: number; headProbeUrl?: string }
  ): void {
    const img = event.currentTarget;
    if (!img.naturalWidth || !img.naturalHeight) {
      return;
    }

    const nw = img.naturalWidth;
    const nh = img.naturalHeight;

    setImageNaturalById((prev) => {
      const next = { ...prev, [id]: { w: nw, h: nh } };
      return next;
    });

    const headUrl = options?.headProbeUrl ?? clipApi.imageUrl(id);
    if (!imageByteProbeStartedRef.current.has(id)) {
      imageByteProbeStartedRef.current.add(id);
      void fetch(headUrl, { method: "HEAD" })
        .then((res) => {
          if (!res.ok) {
            return;
          }
          const cl = res.headers.get("Content-Length");
          if (cl == null || cl.trim() === "") {
            return;
          }
          const n = Number.parseInt(cl, 10);
          if (!Number.isFinite(n) || n < 0) {
            return;
          }
          setImageBytesById((prev) => ({ ...prev, [id]: n }));
        })
        .catch(() => undefined);
    }

    const listMaxH = options?.listMaxHeightPx ?? clipListImagePreviewMaxHeightPx;
    let dispW = nw;
    let dispH = nh;
    if (dispH > listMaxH) {
      dispH = listMaxH;
      dispW = Math.max(1, Math.round((nw * listMaxH) / nh));
    }
    setImageDisplaySizes((prev) => {
      const current = prev[id];
      if (current && current.dispW === dispW && current.dispH === dispH) {
        return prev;
      }
      return { ...prev, [id]: { dispW, dispH } };
    });
  }

  function handleFileChipThumbLoaded(path: string, width: number, height: number): void {
    setImageNaturalByPath((prev) => {
      const current = prev[path];
      if (current && current.w === width && current.h === height) {
        return prev;
      }
      return { ...prev, [path]: { w: width, h: height } };
    });
  }

  function cancelImageHoverPreviewHide(): void {
    if (imageHoverHideTimerRef.current != null) {
      window.clearTimeout(imageHoverHideTimerRef.current);
      imageHoverHideTimerRef.current = null;
    }
  }

  function scheduleImageHoverPreviewHide(): void {
    cancelImageHoverPreviewHide();
    imageHoverHideTimerRef.current = window.setTimeout(() => {
      imageHoverHideTimerRef.current = null;
      setImageHoverTarget(null);
      setImageHoverPreviewItemId(null);
      setImageHoverPreviewSrc(null);
    }, 180);
  }

  function dismissImageHoverPreviewImmediate(): void {
    if (imageHoverHideTimerRef.current != null) {
      window.clearTimeout(imageHoverHideTimerRef.current);
      imageHoverHideTimerRef.current = null;
    }
    setImageHoverTarget(null);
    setImageHoverPreviewItemId(null);
    setImageHoverPreviewSrc(null);
  }
  dismissImageHoverPreviewImmediateRef.current = dismissImageHoverPreviewImmediate;

  function beginClipListImageHoverPreview(
    itemId: string,
    thumb: HTMLImageElement,
    imageSrcOverride?: string
  ): void {
    if (contextMenu != null) {
      return;
    }
    cancelImageHoverPreviewHide();
    setImageHoverTarget(thumb);
    setImageHoverPreviewItemId(itemId);
    setImageHoverPreviewSrc(imageSrcOverride ?? null);
  }

  const imageHoverMetaLine = useMemo((): string | undefined => {
    const hid = imageHoverPreviewItemId;
    if (!hid) {
      return undefined;
    }
    const dim = imageNaturalById[hid];
    const bytes = coalesceNonNegativeByteSize(
      imageBytesById[hid],
      items.find((x) => x.id === hid)?.imageSizeBytes
    );
    if (!dim && bytes == null) {
      return undefined;
    }
    return formatListImageMetaLine(dim, bytes);
  }, [imageHoverPreviewItemId, imageNaturalById, imageBytesById, items]);

  function selectSingle(index: number): void {
    if (index < 0 || index >= visibleItems.length) {
      return;
    }
    const id = visibleItems[index].id;
    setSelectedIds([id]);
    setActiveIndex(index);
    setAnchorIndex(index);
    if (clipInlineEditOpen) {
      setClipInlineEditItemId(id);
    }
  }

  function toggleAt(index: number): void {
    if (index < 0 || index >= visibleItems.length) {
      return;
    }
    const id = visibleItems[index].id;
    setSelectedIds((prev) => (prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id]));
    setActiveIndex(index);
    if (anchorIndexForHostRef.current < 0) {
      setAnchorIndex(index);
    }
    if (clipInlineEditOpen) {
      setClipInlineEditItemId(id);
    }
  }

  function selectRange(from: number, to: number): void {
    if (visibleItems.length === 0) {
      return;
    }

    const start = Math.max(0, Math.min(from, to));
    const end = Math.min(visibleItems.length - 1, Math.max(from, to));
    const ids: string[] = [];
    for (let i = start; i <= end; i += 1) {
      ids.push(visibleItems[i].id);
    }
    setSelectedIds(ids);
    setActiveIndex(to);
    if (clipInlineEditOpen && visibleItems.length > 0) {
      const end = Math.max(0, Math.min(to, visibleItems.length - 1));
      setClipInlineEditItemId(visibleItems[end].id);
    }
  }

  /** Space (no modifier): extend contiguous selection downward from the topmost selected row. */
  function handleSpaceSequentialSelect(isCtrl: boolean): void {
    if (visibleItems.length === 0) {
      return;
    }

    if (isCtrl) {
      if (activeIndexForHostRef.current >= 0) {
        toggleAt(activeIndexForHostRef.current);
      }
      return;
    }

    const selectedIndices = selectedIdsForHostRef.current
      .map((id) => visibleItems.findIndex((x) => x.id === id))
      .filter((i) => i >= 0)
      .sort((a, b) => a - b);

    if (selectedIndices.length === 0) {
      selectSingle(0);
      return;
    }

    const anchor = selectedIndices[0];
    const currentMax = selectedIndices[selectedIndices.length - 1];
    if (currentMax >= visibleItems.length - 1) {
      return;
    }

    const nextMax = currentMax + 1;
    selectRange(anchor, nextMax);
    setAnchorIndex(anchor);
  }

  function onItemClick(index: number, event: MouseEvent<HTMLLIElement>): void {
    bumpListInteraction();
    if (event.shiftKey) {
      const start = anchorIndex >= 0 ? anchorIndex : index;
      selectRange(start, index);
      return;
    }

    if (event.ctrlKey || event.metaKey) {
      toggleAt(index);
      return;
    }

    selectSingle(index);
    if (clipInlineEditOpen) {
      return;
    }
    const id = visibleItems[index]?.id;
    if (!id) {
      return;
    }
    if (clipListExecuteMode === 1) {
      void invoke(() => clipApi.multiPaste({ ids: [id], mode: "selection", sourceHandle: getExecutionSourceHandle() }));
    } else if (clipListExecuteMode === 2) {
      void handleCopy([id]);
    }
  }

  function openContextMenuAtPoint(clientX: number, clientY: number, entries: ClipContextMenuEntry[]): void {
    dismissImageHoverPreviewImmediate();
    setContextMenu(openClipContextMenuAtPoint(clientX, clientY, entries));
  }

  function openContextMenuAt(
    event: MouseEvent<HTMLElement> | globalThis.MouseEvent,
    entries: ClipContextMenuEntry[]
  ): void {
    event.preventDefault();
    openContextMenuAtPoint(event.clientX, event.clientY, entries);
  }

  /** Keyboard M: context menu for current selection or active row (same entries as row right-click). */
  function openSelectionContextMenuFromKeyboard(): void {
    if (visibleItems.length === 0) {
      return;
    }

    let ids = [...selectedIdsForHostRef.current];
    let anchorIdx = activeIndexForHostRef.current;
    if (ids.length === 0) {
      anchorIdx = anchorIdx >= 0 ? anchorIdx : 0;
      const row = visibleItems[anchorIdx];
      if (!row) {
        return;
      }
      ids = [row.id];
      selectSingle(anchorIdx);
    }

    let clientX = window.innerWidth * 0.5;
    let clientY = window.innerHeight * 0.35;
    const listEl = listRef.current;
    const rowIndex = ids.length === 1
      ? visibleItems.findIndex((x) => x.id === ids[0])
      : anchorIdx >= 0
        ? anchorIdx
        : 0;
    if (listEl && rowIndex >= 0) {
      const itemEl = listEl.querySelectorAll("li.item").item(rowIndex) as HTMLElement | undefined;
      if (itemEl) {
        const rect = itemEl.getBoundingClientRect();
        clientX = rect.left + Math.min(rect.width * 0.55, Math.max(48, rect.width - 16));
        clientY = rect.top + rect.height * 0.5;
      }
    }
    openContextMenuAtPoint(clientX, clientY, buildSelectionContextEntries(ids, clientX, clientY));
  }

  openSelectionContextMenuFromKeyboardRef.current = openSelectionContextMenuFromKeyboard;

  /**
   * Mirrors IntelliTools.View.Clipboard.Menu.ClipboardHistoryContextMenuBuilder entry order and visibility.
   * Primary "粘贴" has no WPF equivalent in the builder but kept for web.
   */
  function buildSelectionContextEntries(
    ids: string[],
    originX = 24,
    originY = 24
  ): ClipContextMenuEntry[] {
    const selectionCount = ids.length;
    const isMultiSelection = selectionCount > 1;
    // Right-click may call setSelectedIds then build menu in the same tick; selectedItemMap still reflects the
    // previous selection. Resolve from visibleItems when the map is stale so items like "定位文件" appear on first open.
    const selectedItems = ids
      .map((id) => selectedItemMap.get(id) ?? visibleItems.find((x) => x.id === id))
      .filter((x): x is ClipItemDto => !!x);
    const firstSelectedItem = selectedItems[0] ?? null;
    const hasTextItem = selectedItems.some((x) => isTextLikeClipKind(x.kind));
    const hasFileOrImageItem = selectedItems.some((x) => x.kind === "FileClipItem" || x.kind === "ImageClipItem");
    // ClipboardHistoryContextMenuBuilder: Single, Text, multi-line
    const canSplitLines = selectionCount === 1
      && firstSelectedItem != null
      && isTextLikeClipKind(firstSelectedItem.kind)
      && (firstSelectedItem.summary || firstSelectedItem.displayText || "").includes("\n");
    // ClipboardHistoryContextMenuBuilder: Single, File, multiple paths
    const canSplitFiles = selectionCount === 1
      && firstSelectedItem?.kind === "FileClipItem"
      && firstSelectedItem.fileCount > 1;
    // ClipboardHistoryContextMenuBuilder: Single, Image — "复制为GIF"
    const canCopyAsGif = selectionCount === 1 && firstSelectedItem?.kind === "ImageClipItem";
    const allPinned = selectedItems.length > 0 && selectedItems.every((x) => x.isTop);
    const pinLabel = allPinned ? "取消置顶" : "置顶或取消置顶";
    const canPinOverlay = selectionSupportsPinOverlay(selectedItems);
    const showPinSnipaste = canPinOverlay && pinOverlayStatus.snipasteAvailable;
    const showPinPixPin = canPinOverlay && pinOverlayStatus.pixPinAvailable;
    const pasteVariants: ClipContextMenuEntry[] = [
      {
        kind: "action",
        key: "paste-plain-text",
        label: "纯文本粘贴",
        layout: "tile",
        onClick: () => {
          setContextMenu(null);
          void handlePastePlainText(ids);
        }
      },
      ...(hasTextItem
        ? [{
            kind: "action" as const,
            key: "paste-standard-text",
            label: "规范粘贴",
            layout: "tile" as const,
            onClick: () => {
              setContextMenu(null);
              void handlePasteStandardText(ids);
            }
          }]
        : []),
      {
        kind: "action",
        key: "fifo-paste",
        label: "连续粘贴…",
        layout: "tile",
        onClick: () => {
          setContextMenu(null);
          void openFifoQueuePanel(ids, originX, originY);
        }
      },
      ...(isMultiSelection
        ? [{
            kind: "action" as const,
            key: "reverse-paste",
            label: "逆序粘贴",
            layout: "tile" as const,
            onClick: () => {
              setContextMenu(null);
              void handleMultiPaste("descending", ids);
            }
          }]
        : [])
    ];

    const locateTiles: ClipContextMenuEntry[] =
      hasFileOrImageItem && firstSelectedItem
        ? [
            {
              kind: "action",
              key: "reveal-file",
              label: "定位文件",
              layout: "tile",
              onClick: () => {
                setContextMenu(null);
                void handleReveal(firstSelectedItem.id, "file");
              }
            },
            {
              kind: "action",
              key: "reveal-folder",
              label: "定位文件夹",
              layout: "tile",
              onClick: () => {
                setContextMenu(null);
                void handleReveal(firstSelectedItem.id, "folder");
              }
            }
          ]
        : [];

    const extraRows: ClipContextMenuEntry[] = [
      ...(selectionCount === 1 && firstSelectedItem
        ? [{
            kind: "action" as const,
            key: "edit",
            label: "编辑",
            onClick: () => {
              setContextMenu(null);
              setClipEditorItemId(firstSelectedItem.id);
              setClipEditorOpen(true);
            }
          }]
        : []),
      {
        kind: "action",
        key: "lan-share",
        label: "发送到局域网（所有设备）",
        onClick: () => {
          setContextMenu(null);
          void handleLanShareMany(ids);
        }
      },
      ...(canCopyAsGif && firstSelectedItem
        ? [{
            kind: "action" as const,
            key: "copy-as-gif",
            label: "复制为GIF",
            onClick: () => {
              setContextMenu(null);
              void handleCopyAsGif(firstSelectedItem.id);
            }
          }]
        : []),
      ...(canSplitLines
        ? [{
            kind: "action" as const,
            key: "split-lines",
            label: "按行拆分",
            onClick: () => {
              setContextMenu(null);
              if (firstSelectedItem) {
                void handleSplitLines(firstSelectedItem.id);
              }
            }
          }]
        : []),
      ...(canSplitFiles
        ? [{
            kind: "action" as const,
            key: "split-files",
            label: "按文件拆分",
            onClick: () => {
              setContextMenu(null);
              if (firstSelectedItem) {
                void handleSplitFiles(firstSelectedItem.id);
              }
            }
          }]
        : []),
      ...(showPinSnipaste
        ? [{
            kind: "action" as const,
            key: "pin-snipaste",
            label: "Snipaste贴图",
            onClick: () => {
              setContextMenu(null);
              void handlePinOverlay(ids, "snipaste");
            }
          }]
        : []),
      ...(showPinPixPin
        ? [{
            kind: "action" as const,
            key: "pin-pixpin",
            label: "PixPin贴图",
            onClick: () => {
              setContextMenu(null);
              void handlePinOverlay(ids, "pixpin");
            }
          }]
        : []),
      {
        kind: "action",
        key: "distinct",
        label: "去除重复",
        onClick: () => {
          setContextMenu(null);
          void handleDistinct();
        }
      }
    ];

    const entries: ClipContextMenuEntry[] = [
      {
        kind: "action",
        key: "paste",
        label: isMultiSelection ? "按选择顺序粘贴" : "粘贴",
        layout: "tile",
        onClick: () => {
          setContextMenu(null);
          void handleMultiPaste("selection", ids);
        }
      },
      {
        kind: "action",
        key: "copy-only",
        label: "复制",
        layout: "tile",
        onClick: () => {
          setContextMenu(null);
          void handleCopy(ids);
        }
      },
      {
        kind: "action",
        key: "favorite",
        label: "收藏",
        layout: "tile",
        onClick: () => {
          setContextMenu(null);
          void handleFavoriteMany(ids);
        }
      },
      {
        kind: "action",
        key: "pin-toggle",
        label: pinLabel,
        layout: "tile",
        onClick: () => {
          setContextMenu(null);
          void handleTogglePinMany(ids);
        }
      },
      {
        kind: "action",
        key: "delete",
        label: "删除",
        layout: "tile",
        danger: true,
        onClick: () => {
          setContextMenu(null);
          void handleDeleteMany(ids);
        }
      },
      { kind: "separator", key: "sep-primary" },
      ...(locateTiles.length === 0
        ? [{ kind: "label" as const, key: "label-paste", label: "粘贴方式" }]
        : []),
      ...pasteVariants,
      ...locateTiles,
      ...(extraRows.length > 0
        ? [{ kind: "separator" as const, key: "sep-more" }, ...extraRows]
        : [])
    ];
    return entries;
  }

  function onItemContextMenu(index: number, event: MouseEvent<HTMLLIElement>): void {
    const item = visibleItems[index];
    if (!item) {
      return;
    }
    const selection = selectedIdsForHostRef.current;
    const clickedInSelection = selection.includes(item.id);
    const ids = clickedInSelection ? selection : [item.id];
    if (!clickedInSelection) {
      setSelectedIds([item.id]);
      setActiveIndex(index);
      setAnchorIndex(index);
      if (clipInlineEditOpen) {
        setClipInlineEditItemId(item.id);
      }
    }
    openContextMenuAt(event, buildSelectionContextEntries(ids, event.clientX, event.clientY));
  }

  function onListShellContextMenu(event: MouseEvent<HTMLDivElement>): void {
    const target = event.target as HTMLElement | null;
    if (target?.closest("li.item")) {
      return;
    }
    const entries: ClipContextMenuEntry[] = [
      {
        kind: "action",
        key: "scroll-top",
        label: "回到开头",
        onClick: () => {
          setContextMenu(null);
          scrollListToTop();
        }
      }
    ];
    openContextMenuAt(event, entries);
  }

  function onAppContextMenuCapture(event: MouseEvent<HTMLDivElement>): void {
    event.preventDefault();
  }

  function onItemDoubleClick(index: number, event: MouseEvent<HTMLLIElement>): void {
    if (clipListExecuteMode !== 2 && clipListExecuteMode !== 3) {
      return;
    }
    event.preventDefault();
    if (index < 0 || index >= visibleItems.length) {
      return;
    }
    const id = visibleItems[index].id;
    void invoke(() => clipApi.multiPaste({ ids: [id], mode: "selection", sourceHandle: getExecutionSourceHandle() }));
  }

  function moveActive(delta: number, keepSelection: boolean): void {
    if (visibleItems.length === 0) {
      return;
    }

    const base = activeIndexForHostRef.current >= 0 ? activeIndexForHostRef.current : 0;
    const next = Math.max(0, Math.min(visibleItems.length - 1, base + delta));
    if (keepSelection) {
      const start = anchorIndexForHostRef.current >= 0 ? anchorIndexForHostRef.current : base;
      selectRange(start, next);
    } else {
      selectSingle(next);
    }
  }

  function handleArrowNavigation(key: string, keepSelection: boolean): boolean {
    switch (key) {
      case "ArrowLeft":
      case "ArrowRight": {
        const categoryOrder = baseFilters.map((x) => getFilterKey(x));
        if (categoryOrder.length === 0) {
          return false;
        }
        const delta = key === "ArrowRight" ? 1 : -1;
        setCategory((current) => {
          const currentIndex = categoryOrder.indexOf(current);
          const safeCurrent = currentIndex >= 0 ? currentIndex : 0;
          return categoryOrder[(safeCurrent + delta + categoryOrder.length) % categoryOrder.length];
        });
        return true;
      }
      case "ArrowUp":
        moveActive(-1, keepSelection);
        return true;
      case "ArrowDown":
        moveActive(1, keepSelection);
        return true;
      default:
        return false;
    }
  }

  dispatchNavigationKeyForHostRef.current = (key: string, shiftKey = false): void => {
    if (skipClipArrowNavigationRef.current || clipInlineEditOpenForHostRef.current) {
      return;
    }
    if (key === "Enter") {
      handleKeyboardPaste();
      return;
    }
    if (key === " " || key === "Space") {
      handleSpaceSequentialSelect(false);
      return;
    }
    if (key === "Home") {
      if (shiftKey) {
        selectRange(anchorIndexForHostRef.current >= 0 ? anchorIndexForHostRef.current : activeIndexForHostRef.current, 0);
      } else {
        selectSingle(0);
      }
      return;
    }
    if (key === "End") {
      const items = visibleItemsForHostRef.current;
      if (items.length > 0) {
        if (shiftKey) {
          selectRange(anchorIndexForHostRef.current >= 0 ? anchorIndexForHostRef.current : activeIndexForHostRef.current, items.length - 1);
        } else {
          selectSingle(items.length - 1);
        }
      }
      return;
    }
    handleArrowNavigation(key, shiftKey);
  };

  function onAppKeyDownCapture(event: KeyboardEvent<HTMLDivElement>): void {
    if (isComposingKeyboardEvent(event.nativeEvent)) return;
    if (
      visibleItems.length > 0
      && !event.repeat
      && !event.ctrlKey
      && !event.metaKey
      && !event.altKey
      && !isEditableTextKeyboardTarget(event.target)
      && !skipClipArrowNavigationRef.current
    ) {
      const shortcut = event.key.length === 1 ? event.key.toLowerCase() : "";
      if (shortcut === "m") {
        event.preventDefault();
        bumpListInteraction();
        openSelectionContextMenuFromKeyboard();
        return;
      }
      if (hasMultiSelection) {
        if (shortcut === "a") {
          event.preventDefault();
          bumpListInteraction();
          void handleMultiPaste("ascending");
          return;
        }
        if (shortcut === "b") {
          event.preventDefault();
          bumpListInteraction();
          void handleMultiPaste("descending");
          return;
        }
        if (shortcut === "c") {
          event.preventDefault();
          bumpListInteraction();
          clearSelection();
          return;
        }
      }
    }

    const isCtrlEarly = event.ctrlKey || event.metaKey;
    if (isCtrlEarly && (event.key === "f" || event.key === "F")) {
      if (isEditableTextKeyboardTarget(event.target)) {
        return;
      }
      event.preventDefault();
      bumpListInteraction();
      requestAnimationFrame(() => {
        const el = searchInputRef.current;
        if (!el) {
          return;
        }
        el.focus();
        const end = el.value.length;
        el.setSelectionRange(end, end);
      });
      return;
    }

    if (!isEditableTextKeyboardTarget(event.target) && isSearchActivatorKey(event)) {
      event.preventDefault();
      bumpListInteraction();
      setQuery((prev) => prev + event.key);
      return;
    }

    const domKb = event.nativeEvent as unknown as globalThis.KeyboardEvent;
    if (event.key === "Enter" && !domKb.repeat && !domKb.isComposing) {
      if (shouldDeferEnterPasteToBrowser(event)) {
        return;
      }
      event.preventDefault();
      bumpListInteraction();
      handleKeyboardPaste();
      return;
    }

    if (event.key === " " || event.key === "Spacebar") {
      if (domKb.isComposing) {
        return;
      }
      const t = event.target instanceof Element ? event.target : null;
      const active = document.activeElement instanceof Element ? document.activeElement : null;
      if (shouldDeferListKeyboardShortcutToBrowser(t, active, event.target)) {
        return;
      }
      if (skipClipArrowNavigationRef.current) {
        return;
      }
      event.preventDefault();
      event.stopPropagation();
      bumpListInteraction();
      handleSpaceSequentialSelect(event.ctrlKey || event.metaKey);
      return;
    }

    const isCtrl = event.ctrlKey || event.metaKey;
    if (isCtrl && (event.key === "a" || event.key === "A")) {
      if (isEditableTextKeyboardTarget(event.target)) {
        return;
      }
      event.preventDefault();
      if (visibleItems.length > 0) {
        setSelectedIds(visibleItems.map((x) => x.id));
        if (activeIndex < 0) {
          setActiveIndex(0);
        }
        if (anchorIndex < 0) {
          setAnchorIndex(0);
        }
      }
      return;
    }

    if (isArrowNavigationKey(event.key)) {
      if (hasArrowNavigationShortcutBlockingModifiers(event)) {
        return;
      }
      if (skipClipArrowNavigationRef.current) {
        return;
      }
    }

    const handled = handleArrowNavigation(event.key, event.shiftKey);
    if (handled) {
      event.preventDefault();
      bumpListInteraction();
    }
  }

  function onListKeyDown(event: KeyboardEvent<HTMLUListElement>): void {
    if (isComposingKeyboardEvent(event.nativeEvent)) return;
    if (visibleItems.length === 0) {
      return;
    }

    const isCtrl = event.ctrlKey || event.metaKey;
    switch (event.key) {
      case "ArrowUp":
      case "ArrowDown":
      case "ArrowLeft":
      case "ArrowRight":
        if (hasArrowNavigationShortcutBlockingModifiers(event) || skipClipArrowNavigationRef.current) {
          return;
        }
        event.preventDefault();
        handleArrowNavigation(event.key, event.shiftKey);
        bumpListInteraction();
        break;
      case "Home":
        event.preventDefault();
        bumpListInteraction();
        if (event.shiftKey) {
          const start = anchorIndex >= 0 ? anchorIndex : activeIndex;
          selectRange(start, 0);
        } else {
          selectSingle(0);
        }
        break;
      case "End":
        event.preventDefault();
        bumpListInteraction();
        if (event.shiftKey) {
          const start = anchorIndex >= 0 ? anchorIndex : activeIndex;
          selectRange(start, visibleItems.length - 1);
        } else {
          selectSingle(visibleItems.length - 1);
        }
        break;
      case "a":
      case "A":
        if (isCtrl) {
          event.preventDefault();
          setSelectedIds(visibleItems.map((x) => x.id));
          if (activeIndex < 0) {
            setActiveIndex(0);
          }
          if (anchorIndex < 0) {
            setAnchorIndex(0);
          }
        }
        break;
      default:
        break;
    }
  }

  function listAtBottom(el: HTMLUListElement, bottomSlopPx: number): boolean {
    const remaining = el.scrollHeight - el.scrollTop - el.clientHeight;
    return remaining <= bottomSlopPx;
  }

  function onListScroll(event: UIEvent<HTMLUListElement>): void {
    const el = event.currentTarget;
    bumpListInteraction();
    const prevTop = lastListScrollTopRef.current;
    const nextTop = el.scrollTop;
    syncScrollToTopButtonVisibility(el);
    const now = performance.now();

    if (now < ignoreScrollLoadUntilRef.current) {
      lastListScrollTopRef.current = nextTop;
      return;
    }

    const bottomSlopPx = 4;
    const atBottom = listAtBottom(el, bottomSlopPx);
    const scrolledDown = nextTop > prevTop + 0.5;

    if (!atBottom || !scrolledDown || loadingMoreRef.current) {
      lastListScrollTopRef.current = nextTop;
      return;
    }

    const canLoadMore = hasMore || (total > 0 && items.length < total);
    if (!canLoadMore) {
      lastListScrollTopRef.current = nextTop;
      return;
    }

    lastListScrollTopRef.current = nextTop;
    void loadMore(query, category, separatePinnedUi, advancedFilter);
  }

  /**
   * When already at max scrollTop, "scroll down" does not change scrollTop — onScroll never sees scrolledDown.
   * Wheel at bottom (deltaY > 0 on Windows) still expresses intent to load more.
   */
  function onListWheel(event: WheelEvent<HTMLUListElement>): void {
    if (event.ctrlKey) {
      return;
    }
    const el = event.currentTarget;
    const now = performance.now();
    if (now < ignoreScrollLoadUntilRef.current) {
      return;
    }

    const bottomSlopPx = 4;
    if (!listAtBottom(el, bottomSlopPx) || event.deltaY <= 0) {
      return;
    }

    const canLoadMore = hasMore || (total > 0 && items.length < total);
    if (!canLoadMore || loadingMoreRef.current) {
      return;
    }

    event.preventDefault();
    lastListScrollTopRef.current = el.scrollTop;
    void loadMore(query, category, separatePinnedUi, advancedFilter);
  }

  useLayoutEffect(() => {
    const el = listRef.current;
    if (!el) {
      return;
    }

    let cancelled = false;
    let confirmRaf1 = 0;
    let confirmRaf2 = 0;

    const clearConfirmRafs = (): void => {
      if (confirmRaf1 !== 0) {
        cancelAnimationFrame(confirmRaf1);
        confirmRaf1 = 0;
      }
      if (confirmRaf2 !== 0) {
        cancelAnimationFrame(confirmRaf2);
        confirmRaf2 = 0;
      }
    };

    const applyOverflow = (scrollable: boolean, settled: boolean): void => {
      if (cancelled) {
        return;
      }
      listScrollableRef.current = scrollable;
      listOverflowSettledRef.current = settled;
      setListScrollable(scrollable);
      setListOverflowSettled(settled);
      if (settled) {
        syncScrollToTopButtonVisibility(el);
      }
    };

    // New items: hide load-more chrome until this layout is measured.
    applyOverflow(true, false);

    const measure = (): void => {
      // Keep-alive `hidden` panels report 0×0 — do not treat as non-scrollable.
      if (el.clientHeight < 1) {
        return;
      }

      const scrollable = el.scrollHeight > el.clientHeight + 2;
      if (scrollable) {
        clearConfirmRafs();
        applyOverflow(true, true);
        return;
      }

      // Already confirmed non-scrollable — ignore repeat RO noise.
      if (listOverflowSettledRef.current && !listScrollableRef.current) {
        syncScrollToTopButtonVisibility(el);
        return;
      }

      // Defer "not scrollable" until layout settles (images/flex) so load-more does not flash.
      clearConfirmRafs();
      applyOverflow(true, false);
      confirmRaf1 = requestAnimationFrame(() => {
        confirmRaf2 = requestAnimationFrame(() => {
          confirmRaf1 = 0;
          confirmRaf2 = 0;
          if (cancelled || el.clientHeight < 1) {
            return;
          }
          const nowScrollable = el.scrollHeight > el.clientHeight + 2;
          applyOverflow(nowScrollable, true);
        });
      });
    };

    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);

    // Remeasure when keep-alive panel is shown again.
    let io: IntersectionObserver | null = null;
    if (typeof IntersectionObserver !== "undefined") {
      io = new IntersectionObserver(
        (entries) => {
          if (entries.some((entry) => entry.isIntersecting && entry.intersectionRatio > 0)) {
            measure();
          }
        },
        { threshold: 0 }
      );
      io.observe(el);
    }

    return () => {
      cancelled = true;
      clearConfirmRafs();
      ro.disconnect();
      io?.disconnect();
    };
  }, [items]);

  const canLoadMorePages = hasMore || (total > 0 && items.length < total);
  const showManualLoadMore =
    initialLoaded && listOverflowSettled && canLoadMorePages && !listScrollable;
  const showScrollLoadMoreHint =
    initialLoaded && listOverflowSettled && canLoadMorePages && listScrollable && !loadingMore;

  const listItemHoverPrimaryAction = useMemo(
    () => getClipListItemHoverPrimaryAction(clipListExecuteMode),
    [clipListExecuteMode]
  );

  const clipboardToolbarFilterSummary = useMemo(() => {
    const parts: string[] = [];
    const catFilter = baseFilters.find((f) => getFilterKey(f) === category);
    parts.push(catFilter ? getClipFilterTabDisplayName(catFilter) : "分类");
    if (separatePinnedUi) {
      parts.push("置顶分栏");
    }
    const adv = advancedFilter;
    if (adv.usageFilter === 1) {
      parts.push("已使用");
    } else if (adv.usageFilter === 2) {
      parts.push("未使用");
    }
    if (adv.createTimeFilter === 1) {
      parts.push("近1天");
    } else if (adv.createTimeFilter === 2) {
      parts.push("近2天");
    } else if (adv.createTimeFilter === 7) {
      parts.push("近7天");
    } else if (adv.createTimeFilter === 30) {
      parts.push("近30天");
    } else if (adv.createTimeFilter === -1) {
      if (adv.createTimeFilterStart || adv.createTimeFilterEnd) {
        parts.push(`创建 ${adv.createTimeFilterStart || "…"}~${adv.createTimeFilterEnd || "…"}`);
      } else {
        parts.push("创建日期范围");
      }
    } else if (adv.createTimeFilter === -2) {
      parts.push(adv.createTimeFilterDate ? `创建日 ${adv.createTimeFilterDate}` : "按创建日");
    }
    if (adv.sortType === 1) {
      parts.push("粘贴后置顶");
    }
    const activePf =
      activeCustomProcessFilterId != null
        ? customProcessFilterPresets.find((p) => p.id === activeCustomProcessFilterId)
        : undefined;
    if (activePf) {
      parts.push(`进程·${getProcessFilterPresetDisplayLabel(activePf)}`);
    }
    const q = debouncedQuery.trim();
    if (q.length > 0) {
      parts.push(q.length > 22 ? `搜索「${q.slice(0, 22)}…」` : `搜索「${q}」`);
    }
    return { title: parts.join(" · ") };
  }, [
    baseFilters,
    category,
    separatePinnedUi,
    advancedFilter,
    debouncedQuery,
    activeCustomProcessFilterId,
    customProcessFilterPresets
  ]);

  return (
    <>
    <div
      ref={appRef}
      className="app clipboard-page"
      data-clip-list-layout={clipListLayoutDensity}
      data-clip-list-display={resolvedAppearance.layout}
      data-clip-list-chrome={resolvedAppearance.chrome}
      style={
        {
          "--clip-list-image-preview-max-height": `${clipListImagePreviewMaxHeightPx}px`
        } as CSSProperties
      }
      tabIndex={-1}
      onKeyDownCapture={onAppKeyDownCapture}
      onMouseDownCapture={(e) => {
        // Avoid focus fighting with text inputs (captures before input mousedown); WebView shows a flashing default focus ring.
        if (isEditableTextKeyboardTarget(e.target)) {
          return;
        }
        appRef.current?.focus();
      }}
      onContextMenuCapture={onAppContextMenuCapture}
    >
      <div className="toolbar toolbar-clipboard-search">
        <div className="clipboard-search-cluster">
          <ClipListItemFaIcon glyph={faLightSearch} className="clipboard-search-icon" />
          <FilterBox
            inputRef={searchInputRef}
            value={query}
            onValueChange={setQuery}
            placeholder="搜索剪贴板"
            title={clipboardToolbarFilterSummary.title}
            className="clipboard-toolbar-search-input"
          />
          <div className="filter-popup-anchor" ref={filterPopupRef}>
            <button
              type="button"
              className={`clipboard-filter-trigger ${advancedFilter.sortType !== 0 || advancedFilter.usageFilter !== 0 || advancedFilter.createTimeFilter !== 0 ? "has-filter" : ""}`}
              aria-label="筛选"
              title={`筛选：${clipboardToolbarFilterSummary.title}`}
              aria-expanded={filterPopupOpen}
              aria-haspopup="dialog"
              onClick={() => setFilterPopupOpen((prev) => !prev)}
            >
              <ClipListItemFaIcon glyph={faLightFilter} className="clipboard-toolbar-icon" />
            </button>
          {filterPopupOpen && (
            <div className="clip-filter-panel" role="dialog" aria-label="筛选设置">
              <div className="clip-filter-section">
                <div className="clip-filter-title">粘贴行为：</div>
                <div className="clip-filter-options">
                  <label>
                    <input
                      type="checkbox"
                      checked={advancedFilter.sortType === 1}
                      onChange={(e) => setAutoSortAfterPaste(e.target.checked)}
                    />
                    粘贴后置顶
                  </label>
                </div>
              </div>
              <div className="clip-filter-section">
                <div className="clip-filter-title">按使用状态筛选：</div>
                <div className="clip-filter-options">
                  <label><input type="radio" name="usageFilter" checked={advancedFilter.usageFilter === 0} onChange={() => setAdvancedFilter((prev) => ({ ...prev, usageFilter: 0 }))} />全部</label>
                  <label><input type="radio" name="usageFilter" checked={advancedFilter.usageFilter === 1} onChange={() => setAdvancedFilter((prev) => ({ ...prev, usageFilter: 1 }))} />已使用（使用次数 &gt; 0）</label>
                  <label><input type="radio" name="usageFilter" checked={advancedFilter.usageFilter === 2} onChange={() => setAdvancedFilter((prev) => ({ ...prev, usageFilter: 2 }))} />未使用（使用次数 == 0）</label>
                </div>
              </div>
              <div className="clip-filter-section">
                <div className="clip-filter-title">按创建时间筛选：</div>
                <div className="clip-filter-options">
                  <label><input type="radio" name="createTimeFilter" checked={advancedFilter.createTimeFilter === 0} onChange={() => setAdvancedFilter((prev) => ({ ...prev, createTimeFilter: 0 }))} />忽略</label>
                  <label><input type="radio" name="createTimeFilter" checked={advancedFilter.createTimeFilter === 1} onChange={() => setAdvancedFilter((prev) => ({ ...prev, createTimeFilter: 1 }))} />1天</label>
                  <label><input type="radio" name="createTimeFilter" checked={advancedFilter.createTimeFilter === 2} onChange={() => setAdvancedFilter((prev) => ({ ...prev, createTimeFilter: 2 }))} />2天</label>
                  <label><input type="radio" name="createTimeFilter" checked={advancedFilter.createTimeFilter === 7} onChange={() => setAdvancedFilter((prev) => ({ ...prev, createTimeFilter: 7 }))} />7天</label>
                  <label><input type="radio" name="createTimeFilter" checked={advancedFilter.createTimeFilter === 30} onChange={() => setAdvancedFilter((prev) => ({ ...prev, createTimeFilter: 30 }))} />30天</label>
                  <label><input type="radio" name="createTimeFilter" checked={advancedFilter.createTimeFilter === -1} onChange={() => setAdvancedFilter((prev) => ({ ...prev, createTimeFilter: -1 }))} />按范围</label>
                  <label><input type="radio" name="createTimeFilter" checked={advancedFilter.createTimeFilter === -2} onChange={() => setAdvancedFilter((prev) => ({ ...prev, createTimeFilter: -2 }))} />按日期</label>
                </div>
                {advancedFilter.createTimeFilter === -1 && (
                  <div className="clip-filter-date-range">
                    <input type="date" value={advancedFilter.createTimeFilterStart} onChange={(e) => setAdvancedFilter((prev) => ({ ...prev, createTimeFilterStart: e.target.value }))} />
                    <span>至</span>
                    <input type="date" value={advancedFilter.createTimeFilterEnd} onChange={(e) => setAdvancedFilter((prev) => ({ ...prev, createTimeFilterEnd: e.target.value }))} />
                  </div>
                )}
                {advancedFilter.createTimeFilter === -2 && (
                  <div className="clip-filter-date-single">
                    <input type="date" value={advancedFilter.createTimeFilterDate} onChange={(e) => setAdvancedFilter((prev) => ({ ...prev, createTimeFilterDate: e.target.value }))} />
                  </div>
                )}
              </div>
              <div className="clip-filter-actions">
                <button
                  type="button"
                  onClick={resetAdvancedFilter}
                >
                  重置
                </button>
                <button type="button" onClick={() => setFilterPopupOpen(false)}>完成</button>
              </div>
            </div>
          )}
          </div>
        </div>
        <button
          type="button"
          className={`category-inline-edit-toggle ${clipInlineEditOpen ? "is-active" : ""}`}
          aria-pressed={clipInlineEditOpen}
          aria-label={clipInlineEditOpen ? "退出内联编辑" : "内联编辑"}
          title={clipInlineEditOpen ? "退出内联编辑" : "在页面右侧打开编辑器，单击列表切换条目"}
          onClick={() => toggleClipInlineEdit()}
        >
          <ClipListItemFaIcon glyph={faLightEdit} className="clipboard-toolbar-icon" />
        </button>
      </div>

      <div className="toolbar toolbar-categories">
        <div className="toolbar-categories-cluster">
          <div ref={categoryTabsRef} className="category-tabs" role="tablist" aria-label="剪贴板分类">
            {baseFilters.map((filter, index) => (
              <button
                key={getFilterKey(filter)}
                role="tab"
                aria-selected={category === getFilterKey(filter)}
                aria-label={getClipFilterTabDisplayName(filter)}
                title={getClipFilterTabDisplayName(filter)}
                className={[
                  category === getFilterKey(filter) ? "is-active" : "",
                  clipListTabMode === "icons" ||
                  (clipListTabMode === "default" && isPinnedOnlyTabFilter(filter)) ||
                  isCategoryTabIconOnly(index, categoryTabCount)
                    ? "category-tab--icon-only"
                    : ""
                ]
                  .filter(Boolean)
                  .join(" ")}
                onClick={() => setCategory(getFilterKey(filter))}
              >
                <ClipListItemFaIcon className="category-tab-icon" glyph={categoryToolbarGlyph(filter)} />
                <span className="category-tab-text">{getClipFilterTabDisplayName(filter)}</span>
              </button>
            ))}
            {customProcessFilterPresets.map((preset, presetIndex) => {
              const tabIndex = baseFilters.length + presetIndex;
              return (
              <button
                key={`pf_${preset.id}`}
                type="button"
                role="tab"
                aria-selected={activeCustomProcessFilterId === preset.id}
                className={[
                  activeCustomProcessFilterId === preset.id
                    ? "is-active category-tab--custom"
                    : "category-tab--custom",
                  isCategoryTabIconOnly(tabIndex, categoryTabCount) ? "category-tab--icon-only" : ""
                ]
                  .filter(Boolean)
                  .join(" ")}
                title={preset.includeExeNames.map(stripWindowsExeSuffixForDisplay).join(", ")}
                onClick={() =>
                  setActiveCustomProcessFilterId((cur) => (cur === preset.id ? null : preset.id))
                }
              >
                <span className="category-tab-text">{getProcessFilterPresetDisplayLabel(preset)}</span>
              </button>
              );
            })}
            <button
              type="button"
              className={[
                "category-tab-add-process-filter",
                isCategoryTabIconOnly(categoryTabCount - 2, categoryTabCount) ? "category-tab--icon-only" : ""
              ]
                .filter(Boolean)
                .join(" ")}
              title="添加进程筛选"
              aria-label="添加进程筛选"
              onClick={() => void openProcessFilterEditor()}
            >
              <ClipListItemFaIcon glyph={faLightPlus} className="category-tab-icon category-tab-add-icon" />
            </button>
            <button
              type="button"
              className={[
                "category-tab-customize-filters",
                isCategoryTabIconOnly(categoryTabCount - 1, categoryTabCount) ? "category-tab--icon-only" : ""
              ]
                .filter(Boolean)
                .join(" ")}
              title="自定义分类标签"
              aria-label="自定义分类标签"
              onClick={() => openFilterTabsEditor()}
            >
              <span className="category-tab-text">自定义</span>
            </button>
          </div>
        </div>
      </div>

      <div className={`clipboard-page-body ${clipInlineEditOpen ? "clipboard-page-body--inline-edit" : ""}`}>
        <div className="clipboard-page-body-list">
          {(!!persistentErrorText || showManualLoadMore) ? (
              <div className="status" role="status">
                {showManualLoadMore && (
                  <button
                    type="button"
                    className="status-load-more"
                    disabled={loadingMore}
                    onClick={() => void loadMore(query, category, separatePinnedUi, advancedFilter)}
                  >
                    加载更多
                  </button>
                )}
                {!!persistentErrorText && (
                  <span className="error" aria-live="polite">
                    错误: {persistentErrorText}
                  </span>
                )}
              </div>
            ) : null}

          <div className="list-shell" onContextMenu={onListShellContextMenu}>
        {hasMultiSelection && (
          <div className="list-floating-actions" role="toolbar" aria-label="多选粘贴操作">
            <button
              type="button"
              title="顺序粘贴 (A)"
              onClick={() => void handleMultiPaste("ascending")}
            >
              <ClipListItemFaIcon className="list-floating-action-icon" glyph={faLightSortAlphaDown} size={14} />
              <span className="list-floating-action-label">顺序粘贴</span>
              <kbd className="list-floating-action-kbd">A</kbd>
            </button>
            <button
              type="button"
              title="逆序粘贴 (B)"
              onClick={() => void handleMultiPaste("descending")}
            >
              <ClipListItemFaIcon className="list-floating-action-icon" glyph={faLightSortAlphaUp} size={14} />
              <span className="list-floating-action-label">逆序粘贴</span>
              <kbd className="list-floating-action-kbd">B</kbd>
            </button>
            <button
              type="button"
              className="danger"
              title="取消选择 (C)"
              onClick={clearSelection}
            >
              <ClipListItemFaIcon className="list-floating-action-icon" glyph={faLightTimes} size={14} />
              <span className="list-floating-action-label">取消选择</span>
              <kbd className="list-floating-action-kbd">C</kbd>
            </button>
          </div>
        )}
        <ul
          ref={listRef}
          className="list"
          role="listbox"
          tabIndex={0}
          aria-multiselectable="true"
          onKeyDown={onListKeyDown}
          onScroll={onListScroll}
          onWheel={onListWheel}
        >
        {visibleItems.map((item, index) => {
          const selected = selectedIds.includes(item.id);
          const active = index === activeIndex;
          const isFileItem = item.kind === "FileClipItem";
          const isImageItem = item.kind === "ImageClipItem";
          const imRichSegments = item.imRichSegments ?? [];
          const isImRichItem = item.kind === "QQRichTextItem" && imRichSegments.length > 0;
          const isStepItem =
            isStepClipKind(item.kind) && hasStepPresentationContent(item.stepPresentation);
          const imageRowSizeBytes = isImageItem
            ? coalesceNonNegativeByteSize(imageBytesById[item.id], item.imageSizeBytes)
            : null;
          const kindLabel = getClipKindDisplayLabel(item.kind);
          const textCharCount =
            item.textLength ??
            [...(item.displayText || item.title || item.summary || "")].length;
          const naturalCreateTime = formatNaturalTime(item.createTime);
          const sourceProcessName = (item.sourceProcessName || "").trim();
          const displayText = normalizeClipListDisplayText(
            item.displayText || item.title || item.summary || ""
          );
          const serverHitRanges = item.highlightHitRanges;
          const usesServerHitRanges = serverHitRanges != null && serverHitRanges.length > 0;
          const highlightedSource = item.highlightedText || displayText;
          // Keep server snippet indices aligned: do not normalize when host sent ranges.
          const highlightedRaw = usesServerHitRanges
            ? highlightedSource
            : normalizeClipListDisplayText(highlightedSource);
          const searchQueryForHits = debouncedQuery.trim();
          const rawHighlightHitRanges: readonly ClipHighlightHitRange[] = usesServerHitRanges
            ? serverHitRanges!
            : searchQueryForHits.length > 0
              ? fallbackHighlightHitRanges(highlightedRaw, searchQueryForHits)
              : [];
          // Flatten newlines so 2-line clamp can show the mark (host also collapses; FE remaps stale payloads).
          const flattenedHighlight =
            searchQueryForHits.length > 0 && (rawHighlightHitRanges.length > 0 || highlightedRaw.includes("\n"))
              ? flattenListHighlightForClamp(highlightedRaw, rawHighlightHitRanges)
              : { text: highlightedRaw, ranges: [...rawHighlightHitRanges] };
          const highlightedText = flattenedHighlight.text;
          const highlightHitRanges: readonly ClipHighlightHitRange[] =
            flattenedHighlight.ranges.length > 0
              ? flattenedHighlight.ranges
              : searchQueryForHits.length > 0
                ? fallbackHighlightHitRanges(highlightedText, searchQueryForHits)
                : [];
          const summaryNormalized = normalizeClipListDisplayText(item.summary);
          const fileEntries = isFileItem
            ? (item.filePaths ?? []).map((x) => x.trim()).filter(Boolean)
            : [];
          const fileInfos = isFileItem
            ? (fileInfoMap[item.id] ?? fileEntries.map((path) => ({
              path,
              name: getFileName(path),
              exists: true,
              sizeBytes: null,
              sizeText: ""
            })))
            : [];
          const fileDisplayEntries = fileInfos.map((info) => ({
            ...info,
            name: info.name || getFileName(info.path),
            sizeLabel: info.sizeText || formatFileSize(info.sizeBytes)
          })).filter((x) => !!x.name);
          const filePreviewEntries = fileDisplayEntries.slice(0, fileChipPreviewLimit);
          const hasFileOverflow = fileDisplayEntries.length > filePreviewEntries.length;
          const useFileWrapLayout = isFileItem && fileDisplayEntries.length > 0;
          // Native `title` tooltips must keep original newlines; list body uses *_Normalized (whitespace collapsed).
          const tooltipFullText =
            isFileItem && fileDisplayEntries.length > 0
              ? fileDisplayEntries.map((entry) => `${entry.path}${entry.exists ? "" : " (missing)"}`).join("\n")
              : (() => {
                  const stepPreview = item.stepPresentation?.previewText?.trim() ?? "";
                  if (isStepItem && stepPreview.length > 0) {
                    return stepPreview;
                  }
                  const summaryRaw = (item.summary || "").trim();
                  const titleRaw = (item.title || "").trim();
                  const displayRaw = (item.displayText || "").trim();
                  if (summaryRaw.length > 0 && summaryRaw !== "{" && summaryRaw !== "}") {
                    return summaryRaw;
                  }
                  if (titleRaw.length > 0 && titleRaw !== "(No title)") {
                    return titleRaw;
                  }
                  return displayRaw;
                })();
          const filePrimary = fileDisplayEntries[0]?.name || displayText;
          const secondaryText = summaryNormalized && summaryNormalized !== displayText ? summaryNormalized : "";
          const fileCountStat = item.fileCount || fileEntries.length || 1;
          const kindBadgeLabel = isTextLikeClipKind(item.kind)
            ? `${textCharCount} 字符`
            : isFileItem
              ? `${fileCountStat} 个文件`
              : kindLabel;
          const openShellPathFromInline = (path: string) => {
            void invoke(() => clipApi.openShellPath(path));
          };
          const textLinePathCandidate = !isFileItem && !isImageItem ? getSingleLinePathCandidateForListItem(item) : "";
          const textLinePathMissing =
            textLinePathCandidate !== "" &&
            looksLikeSingleLineProbedLocalPath(textLinePathCandidate) &&
            listPathExistence[textLinePathCandidate] === false;
          const textLineImagePath =
            textLinePathCandidate !== "" &&
            isTextLineLocalImagePath(textLinePathCandidate) &&
            !textLinePathMissing
              ? textLinePathCandidate
              : "";
          const singleImageFileEntry =
            isFileItem &&
            fileDisplayEntries.length === 1 &&
            fileDisplayEntries[0].exists !== false &&
            isLocalImageFilePath(fileDisplayEntries[0].path)
              ? fileDisplayEntries[0]
              : null;
          const showListImagePreview = isImageItem || singleImageFileEntry != null || textLineImagePath !== "";
          const showKindFloatBadge =
            isTextLikeClipKind(item.kind) ||
            (isFileItem && !showListImagePreview);
          const listImagePreviewKey = item.id;
          const listImageRowSizeBytes = isImageItem
            ? imageRowSizeBytes
            : singleImageFileEntry?.sizeBytes ?? null;
          const listImageMetaLine = formatListImageMetaLine(
            imageNaturalById[listImagePreviewKey],
            listImageRowSizeBytes
          );
          const showListImageMetaOnItem =
            listImageMetaLine != null &&
            (isImageItem || singleImageFileEntry != null || textLineImagePath !== "");
          const onListImageHoverEnter = (thumb: HTMLImageElement, srcOverride?: string): void => {
            if (!clipListImageHoverPreviewEnabled) {
              dismissImageHoverPreviewImmediate();
              return;
            }
            if (shouldSkipClipListImageHoverPreview(thumb, clipListImagePreviewMaxHeightPx)) {
              dismissImageHoverPreviewImmediate();
              return;
            }
            beginClipListImageHoverPreview(item.id, thumb, srcOverride);
          };
          if (resolvedAppearance.layout === "minimal") {
            return (
              <ClipListItemMinimalRow
                key={item.id}
                item={item}
                index={index}
                selected={selected}
                active={active}
                tooltipFullText={tooltipFullText}
                highlightedText={highlightedText}
                highlightHitRanges={highlightHitRanges}
                filePrimary={filePrimary}
                fileDisplayEntries={fileDisplayEntries}
                isFileItem={isFileItem}
                isImageItem={isImageItem}
                singleImageFileEntry={singleImageFileEntry}
                textLineImagePath={textLineImagePath}
                textLinePathMissing={textLinePathMissing}
                listImagePreviewKey={listImagePreviewKey}
                clipListImagePreviewMaxHeightPx={clipListImagePreviewMaxHeightPx}
                imageDisplaySizes={imageDisplaySizes}
                imageNaturalByPath={imageNaturalByPath}
                showProcess={resolvedAppearance.showProcess}
                showTime={resolvedAppearance.showTime}
                hoverActions={resolvedAppearance.hoverActions}
                primaryAction={listItemHoverPrimaryAction}
                renderHighlightedText={renderHighlightedTextWithLinks}
                openShellPathFromInline={openShellPathFromInline}
                onDragStart={onClipItemDragStart}
                onClick={onItemClick}
                onDoubleClick={onItemDoubleClick}
                onContextMenu={onItemContextMenu}
                onMouseEnterFile={(id) => void ensureFileInfos(id)}
                onPrimaryAction={handleListItemHoverPrimaryAction}
                onEdit={(id) => {
                  setClipEditorItemId(id);
                  setClipEditorOpen(true);
                }}
                onTogglePin={(id) => void handleTogglePin(id)}
                onFavorite={(id) => void handleFavorite(id)}
                onDelete={(id) => void handleDelete(id)}
                onOpenFilePath={(path) => void handleOpenClipItemPath(item.id, path)}
                onFileChipThumbLoaded={handleFileChipThumbLoaded}
                onImageLoaded={handleImageLoaded}
                onListImageHoverEnter={onListImageHoverEnter}
                onListImageHoverLeave={scheduleImageHoverPreviewHide}
              />
            );
          }
          return (
            <li
              key={item.id}
              role="option"
              aria-selected={selected}
              className={`item ${item.isTop ? "item-top" : ""} ${selected ? "item-selected" : ""} ${active ? "item-active" : ""}`}
              draggable
              onDragStart={(event) => onClipItemDragStart(item, event)}
              onClick={(event) => onItemClick(index, event)}
              onDoubleClick={(event) => onItemDoubleClick(index, event)}
              onContextMenu={(event) => onItemContextMenu(index, event)}
              onMouseEnter={() => {
                if (isFileItem) {
                  void ensureFileInfos(item.id);
                }
              }}
              title={tooltipFullText}
            >
              <ClipHistoryMarker item={item} />
              <div className="item-header">
                <div className="item-title-wrap">
                  <span className="item-index">{index + 1}</span>
                  {resolvedAppearance.showProcess && !!sourceProcessName && (
                    <span
                      className="kind kind-process-icon"
                      title={sourceProcessName}
                      aria-label={`来源进程 ${sourceProcessName}`}
                    >
                      <IconControl proc={sourceProcessName} size={16} />
                    </span>
                  )}
                  {resolvedAppearance.showTime && !!naturalCreateTime && (
                    <span className="item-time" title={item.createTime}>{naturalCreateTime}</span>
                  )}
                </div>
                <div className="item-header-right">
                  <ClipListItemHoverActions
                    variant="standard"
                    itemId={item.id}
                    isTop={item.isTop}
                    primaryAction={listItemHoverPrimaryAction}
                    visibleActions={resolvedAppearance.hoverActions}
                    onPrimaryAction={handleListItemHoverPrimaryAction}
                    onEdit={(id) => {
                      setClipEditorItemId(id);
                      setClipEditorOpen(true);
                    }}
                    onTogglePin={(id) => void handleTogglePin(id)}
                    onFavorite={(id) => void handleFavorite(id)}
                    onDelete={(id) => void handleDelete(id)}
                  />
                </div>
              </div>
              <div
                className={`item-main${showListImagePreview ? " item-main--image" : ""}${
                  singleImageFileEntry ? " item-main--image-file" : ""
                }`}
              >
                {isFileItem ? (
                  <>
                    {singleImageFileEntry ? (
                      <div className="item-image-file-block">
                        <ClipListLocalImagePreview
                          previewKey={listImagePreviewKey}
                          imageSrc={clipApi.localImageUrl(singleImageFileEntry.path)}
                          alt={singleImageFileEntry.name || displayText || "image preview"}
                          maxHeightPx={clipListImagePreviewMaxHeightPx}
                          displaySize={imageDisplaySizes[listImagePreviewKey]}
                          zoomStyle={getClipImageDpiCompensationZoomStyle() ?? undefined}
                          onImageLoaded={(key, event) =>
                            handleImageLoaded(key, event, {
                              headProbeUrl: clipApi.localImageUrl(singleImageFileEntry.path)
                            })
                          }
                          onMouseEnterPreview={(thumb) =>
                            onListImageHoverEnter(thumb, clipApi.localImageUrl(singleImageFileEntry.path))
                          }
                          onMouseLeavePreview={scheduleImageHoverPreviewHide}
                        />
                        <div
                          className={`item-file-image-footer${
                            singleImageFileEntry.exists === false ? " item-file-image-footer-missing" : ""
                          }`}
                          title={singleImageFileEntry.path}
                        >
                          <span className="item-file-image-footer-name">{singleImageFileEntry.name}</span>
                          <button
                            type="button"
                            className="item-file-open-link"
                            aria-label={`打开 ${singleImageFileEntry.name}`}
                            title={
                              singleImageFileEntry.exists === false
                                ? "路径不存在"
                                : "在资源管理器或默认应用中打开"
                            }
                            disabled={singleImageFileEntry.exists === false}
                            onClick={(e) => {
                              e.stopPropagation();
                              void handleOpenClipItemPath(item.id, singleImageFileEntry.path);
                            }}
                          >
                            打开
                          </button>
                        </div>
                      </div>
                    ) : useFileWrapLayout ? (
                      <div className="item-title primary-text item-file-primary item-file-primary-wrap" title={tooltipFullText}>
                        <div className="item-file-wrap">
                          {filePreviewEntries.map((entry, fileIndex) => {
                            const entryIsImage =
                              entry.exists !== false && isLocalImageFilePath(entry.path);
                            const entryImageMetaLine = entryIsImage
                              ? formatListImageMetaLine(imageNaturalByPath[entry.path], entry.sizeBytes)
                              : undefined;
                            const showEntrySizeLabel =
                              !!entry.sizeLabel &&
                              !entryIsImage &&
                              fileIndex === filePreviewEntries.length - 1 &&
                              !hasFileOverflow;
                            return (
                            <div
                              key={entry.path}
                              className={`item-file-chip ${entry.exists ? "" : "item-file-chip-missing"}`}
                              title={entry.path}
                            >
                              <ClipListFileChipIcon
                                path={entry.path}
                                exists={entry.exists !== false}
                                onThumbLoaded={handleFileChipThumbLoaded}
                              />
                              <span className="item-file-chip-name">{entry.name}</span>
                              {entryImageMetaLine ? (
                                <span className="item-file-chip-image-meta" title={entryImageMetaLine}>
                                  {entryImageMetaLine}
                                </span>
                              ) : null}
                              {showEntrySizeLabel ? (
                                <span className="item-file-chip-size">{entry.sizeLabel}</span>
                              ) : null}
                              <button
                                type="button"
                                className="item-file-open-link"
                                aria-label={`打开 ${entry.name}`}
                                title={entry.exists ? "在资源管理器或默认应用中打开" : "路径不存在"}
                                disabled={!entry.exists}
                                onClick={(e) => {
                                  e.stopPropagation();
                                  void handleOpenClipItemPath(item.id, entry.path);
                                }}
                              >
                                打开
                              </button>
                            </div>
                            );
                          })}
                          {hasFileOverflow && (
                            <span className="item-file-chip item-file-chip-ellipsis" title={`还有 ${fileDisplayEntries.length - filePreviewEntries.length} 个文件`}>
                              ...
                            </span>
                          )}
                        </div>
                      </div>
                    ) : (
                      <div className="item-title primary-text item-file-primary item-file-primary-inline" title={tooltipFullText}>
                        {fileEntries[0] ? (
                          <div
                            className={`item-file-chip item-file-chip-single${
                              fileDisplayEntries.length > 0 && fileDisplayEntries[0]?.exists === false
                                ? " item-file-chip-missing"
                                : ""
                            }`}
                            title={fileEntries[0]}
                          >
                            <span className="item-file-primary-text">
                              <ClipListFileChipIcon
                                path={fileEntries[0]}
                                exists={fileDisplayEntries[0]?.exists !== false}
                              />
                              {renderHighlightedTextWithLinks(
                                highlightedText || filePrimary,
                                openShellPathFromInline,
                                highlightHitRanges
                              )}
                            </span>
                            <button
                              type="button"
                              className="item-file-open-link"
                              aria-label={`打开 ${filePrimary}`}
                              title={
                                fileDisplayEntries[0]?.exists === false
                                  ? "路径不存在"
                                  : "在资源管理器或默认应用中打开"
                              }
                              disabled={fileDisplayEntries[0]?.exists === false}
                              onClick={(e) => {
                                e.stopPropagation();
                                void handleOpenClipItemPath(item.id, fileEntries[0]);
                              }}
                            >
                              打开
                            </button>
                          </div>
                        ) : (
                          <>
                            {renderHighlightedTextWithLinks(
                              highlightedText || filePrimary,
                              openShellPathFromInline,
                              highlightHitRanges
                            )}
                          </>
                        )}
                      </div>
                    )}
                  </>
                ) : isImageItem ? (
                  <ClipListLocalImagePreview
                    previewKey={listImagePreviewKey}
                    imageSrc={clipApi.imageUrl(item.id)}
                    alt={displayText || "image preview"}
                    maxHeightPx={clipListImagePreviewMaxHeightPx}
                    displaySize={imageDisplaySizes[listImagePreviewKey]}
                    zoomStyle={getClipImageDpiCompensationZoomStyle() ?? undefined}
                    onImageLoaded={handleImageLoaded}
                    onMouseEnterPreview={(thumb) => onListImageHoverEnter(thumb)}
                    onMouseLeavePreview={scheduleImageHoverPreviewHide}
                  />
                ) : isStepItem && item.stepPresentation ? (
                  <ClipStepListPreview presentation={item.stepPresentation} compact />
                ) : (
                  <>
                    {isImRichItem ? (
                      <ImRichMixedPreview
                        segments={imRichSegments}
                        compact
                        onImageMouseEnter={(thumb, src) => onListImageHoverEnter(thumb, src)}
                        onImageMouseLeave={scheduleImageHoverPreviewHide}
                      />
                    ) : null}
                    {textLineImagePath ? (
                      <ClipListLocalImagePreview
                        previewKey={listImagePreviewKey}
                        imageSrc={clipApi.localImageUrl(textLineImagePath)}
                        alt={getFileName(textLineImagePath) || "image preview"}
                        maxHeightPx={clipListImagePreviewMaxHeightPx}
                        displaySize={imageDisplaySizes[listImagePreviewKey]}
                        zoomStyle={getClipImageDpiCompensationZoomStyle() ?? undefined}
                        onImageLoaded={handleImageLoaded}
                        onMouseEnterPreview={(thumb) =>
                          onListImageHoverEnter(thumb, clipApi.localImageUrl(textLineImagePath))
                        }
                        onMouseLeavePreview={scheduleImageHoverPreviewHide}
                      />
                    ) : null}
                    <div
                      className={`item-title primary-text${textLinePathMissing ? " item-title--path-row" : ""}${isImRichItem ? " item-title--im-rich" : ""}`}
                      title={tooltipFullText}
                    >
                      {!isImRichItem
                        ? renderHighlightedTextWithLinks(
                            highlightedText,
                            openShellPathFromInline,
                            highlightHitRanges
                          )
                        : null}
                      {textLinePathMissing ? (
                        <span
                          className="item-path-missing-badge"
                          title="路径在磁盘上不存在或不可访问"
                          aria-label="路径不存在"
                        >
                          缺失
                        </span>
                      ) : null}
                    </div>
                    {!!secondaryText && (
                      <div className="summary-text" title={(item.summary || "").trim()}>
                        {renderHighlightedTextWithLinks(secondaryText, openShellPathFromInline)}
                      </div>
                    )}
                  </>
                )}
                {showListImageMetaOnItem ? (
                  <span className="item-image-meta-badge" title={listImageMetaLine}>
                    {listImageMetaLine}
                  </span>
                ) : null}
                {showKindFloatBadge ? (
                  <span className="kind kind--item-float">{kindBadgeLabel}</span>
                ) : null}
              </div>
            </li>
          );
        })}
        <li className="list-loading" aria-busy={loadingMore || undefined}>
          {showScrollLoadMoreHint
            ? "在底部向下滚动滚轮加载更多"
            : !loadingMore && initialLoaded && !canLoadMorePages && items.length > 0
              ? "已加载全部"
              : ""}
        </li>
        </ul>
        {showScrollToTopButton ? (
          <button
            type="button"
            className="list-floating-scroll-top"
            title="回到开头"
            aria-label="回到开头"
            onClick={scrollListToTop}
          >
            <ClipListItemFaIcon className="list-floating-scroll-top-icon" glyph={faLightArrowUp} size={15} />
          </button>
        ) : null}
          </div>
        </div>

        {clipInlineEditOpen ? (
          <div className="clipboard-page-body-editor">
            <Suspense fallback={null}>
              <ClipEditorMain
                itemId={clipInlineEditItemId}
                onClose={() => {
                  setClipInlineEditOpen(false);
                  setClipInlineEditItemId(null);
                }}
                onSaved={() => void refreshAfterMutation()}
                persistAfterSave
                enableEscapeClose
                className="clipboard-page-inline-clip-editor-main"
                emptyContent={clipInlineEditEmpty}
              />
            </Suspense>
          </div>
        ) : null}
      </div>

      <ClipBottomToolbar
        variant="clipboard"
        total={total}
        loaded={visibleItems.length}
        settingsOpen={bottomToolbarSettingsOpen}
        onSettingsOpenChange={setBottomToolbarSettingsOpen}
        settingsPopupRef={listSettings.bottomToolbarSettingsPopupRef}
        clipListLayoutDensity={clipListLayoutDensity}
        appearanceSlot={appearanceSlot}
        customAppearance={customAppearance}
        clipListImagePreviewMaxHeightPx={clipListImagePreviewMaxHeightPx}
        clipListExecuteMode={clipListExecuteMode}
        enableNoFocusMode={enableNoFocusMode}
        dismissBehavior={dismissBehavior}
        onLayoutDensityChange={handleClipListLayoutDensityChange}
        onAppearanceSlotChange={handleClipListAppearanceSlotChange}
        onCustomAppearanceChange={handleCustomAppearanceChange}
        onCopyPresetToCustom={handleCopyPresetToCustom}
        onImagePreviewMaxHeightChange={handleClipListImagePreviewMaxHeightChange}
        onExecuteModeChange={handleClipListExecuteModeChange}
        onEnableNoFocusModeChange={handleEnableNoFocusModeChange}
        onDismissBehaviorChange={handleDismissBehaviorChange}
        showClipboardOnlySettings
        separatePinnedUi={separatePinnedUi}
        clipListImageHoverPreviewEnabled={clipListImageHoverPreviewEnabled}
        onSeparatePinnedUiChange={handleSeparatePinnedUiChange}
        onImageHoverPreviewChange={handleClipListImageHoverPreviewChange}
        onClipboardAdd={() => {
          setAddTextDraft("");
          setAddTextLineByLine(true);
          setAddTextOpen(true);
        }}
        onClipboardClear={() => setClearConfirmOpen(true)}
        onCustomizeCategoryTabs={() => {
          setBottomToolbarSettingsOpen(false);
          openFilterTabsEditor();
        }}
      />
      {addTextOpen && (
        <div
          className="clip-clear-dialog-overlay"
          role="presentation"
          onClick={() => setAddTextOpen(false)}
        >
          <div
            className="clip-clear-dialog clip-add-text-dialog"
            role="dialog"
            aria-modal="true"
            aria-labelledby="clip-add-text-dialog-title"
            onClick={(e) => e.stopPropagation()}
          >
            <div id="clip-add-text-dialog-title" className="clip-clear-dialog-title">
              添加文本
            </div>
            <p className="clip-clear-dialog-desc">
              将内容加入剪贴历史。勾选「每行一条」时按换行拆成多条；否则整段作为一条。
            </p>
            <label className="clip-add-text-option" htmlFor="clip-add-text-line-mode">
              <input
                id="clip-add-text-line-mode"
                type="checkbox"
                checked={addTextLineByLine}
                onChange={(e) => setAddTextLineByLine(e.target.checked)}
              />
              每行一条记录
            </label>
            <textarea
              ref={addTextAreaRef}
              id="clip-add-text-body"
              className="clip-add-text-textarea"
              aria-label="要添加的文本"
              value={addTextDraft}
              placeholder={"每行一条时请换行输入\n例如：\n第一行\n第二行"}
              onChange={(e) => setAddTextDraft(e.target.value)}
            />
            <div className="clip-clear-dialog-actions">
              <button type="button" className="clip-clear-dialog-btn" onClick={() => setAddTextOpen(false)}>
                取消
              </button>
              <button type="button" className="clip-clear-dialog-btn" onClick={() => void handleAddTextSubmit()}>
                添加
              </button>
            </div>
          </div>
        </div>
      )}
      {deferredClearPending ? (
        <div className="clipboard-deferred-clear-banner-host">
          <ClipDeferredClearBanner
            pending={deferredClearPending}
            secondsLeft={deferredClearSecondsLeft}
            onUndo={() => void handleUndoDeferredClear()}
          />
        </div>
      ) : null}
      {clearConfirmOpen && (
        <div
          className="clip-clear-dialog-overlay"
          role="presentation"
          onClick={() => setClearConfirmOpen(false)}
        >
          <div
            className="clip-clear-dialog"
            role="dialog"
            aria-modal="true"
            aria-labelledby="clip-clear-dialog-title"
            onClick={(e) => e.stopPropagation()}
          >
            <div id="clip-clear-dialog-title" className="clip-clear-dialog-title">
              清空剪贴历史
            </div>
            <p className="clip-clear-dialog-desc">
              确认后将立即从列表隐藏所选范围；约 5 秒内可撤销，超时后才会永久删除。
            </p>
            <div className="clip-clear-dialog-actions">
              <button
                type="button"
                className="clip-clear-dialog-btn danger"
                onClick={() => {
                  setClearConfirmOpen(false);
                  void handleClearAll();
                }}
              >
                清空全部
              </button>
              <button
                type="button"
                className="clip-clear-dialog-btn warn"
                onClick={() => {
                  setClearConfirmOpen(false);
                  void handleClearNonTop();
                }}
              >
                清空非置顶
              </button>
              <button type="button" className="clip-clear-dialog-btn" onClick={() => setClearConfirmOpen(false)}>
                取消
              </button>
            </div>
          </div>
        </div>
      )}
      <ClipContextMenuOverlay
        menu={contextMenu}
        onDismiss={() => setContextMenu(null)}
        menuRef={contextMenuRef}
        ariaLabel="剪贴板右键菜单"
      />
      <FifoPasteQueuePanel
        panel={fifoPanel}
        panelRef={fifoPanelRef}
        onDismiss={() => setFifoPanel(null)}
        onSelectStart={(index) => {
          setFifoPanel((current) => current ? { ...current, startIndex: index } : current);
        }}
        onStart={() => {
          void startFifoPasteFromPanel();
        }}
      />
      {clipEditorOpen ? (
        <Suspense fallback={null}>
          <ClipItemEditorDrawer
            open={clipEditorOpen}
            itemId={clipEditorItemId}
            onClose={() => {
              setClipEditorOpen(false);
              setClipEditorItemId(null);
            }}
            onSaved={() => void refreshAfterMutation()}
          />
        </Suspense>
      ) : null}
    </div>
    <ClipImageHoverPreviewPortal
      open={
        contextMenu == null && clipListImageHoverPreviewEnabled && imageHoverPreviewItemId != null && imageHoverTarget != null
      }
      target={imageHoverTarget}
      imageSrc={
        imageHoverPreviewSrc ??
        (imageHoverPreviewItemId != null ? clipApi.imageUrl(imageHoverPreviewItemId) : "")
      }
      metaLine={imageHoverMetaLine}
      imageZoomStyle={getClipImageDpiCompensationZoomStyle() ?? undefined}
      scrollRootRef={listRef}
      onTargetNotVisible={dismissImageHoverPreviewImmediate}
      onMouseEnter={cancelImageHoverPreviewHide}
      onMouseLeave={scheduleImageHoverPreviewHide}
    />
      {processFilterEditorOpen && (
        <div
          className="clip-clear-dialog-overlay"
          role="presentation"
          onClick={() => closeProcessFilterEditor()}
        >
          <div
            className="clip-clear-dialog clip-process-filter-editor"
            role="dialog"
            aria-modal="true"
            aria-labelledby="clip-process-filter-editor-title"
            onClick={(e) => e.stopPropagation()}
          >
            <div id="clip-process-filter-editor-title" className="clip-clear-dialog-title">
              添加进程筛选
            </div>
            <p className="clip-clear-dialog-desc">
              从已记录来源进程中多选，并可勾选「前台」以包含当前前台进程（foreground）。与上方分类正交叠加。
            </p>
            {processCatalogLoadError ? (
              <p className="clip-process-filter-editor-error" role="alert">
                加载进程列表失败: {processCatalogLoadError}
              </p>
            ) : null}
            {processPresetError ? (
              <div>
                <p className="clip-process-filter-editor-error" role="alert">{processPresetError}</p>
                <button type="button" className="clip-clear-dialog-btn"
                  disabled={processPresetLoading || processPresetSaving}
                  onClick={() => void loadProcessFilterPresets()}>重新加载预设</button>
              </div>
            ) : null}
            <label className="clip-process-filter-editor-field">
              <span>名称（可选，留空则按所选进程自动生成）</span>
              <input
                type="text"
                value={editorDisplayName}
                onChange={(e) => setEditorDisplayName(e.target.value)}
                placeholder="留空则显示为所选 exe 与「前台」组合"
              />
            </label>
            <div className="clip-process-filter-editor-section">
              <div className="clip-filter-title">已保存的筛选</div>
              {customProcessFilterPresets.length === 0 ? (
                <p className="clip-process-filter-editor-muted">
                  {processPresetReady ? "暂无" : processPresetError ? "预设未加载" : "加载中…"}
                </p>
              ) : (
                <ul className="clip-process-filter-preset-list">
                  {customProcessFilterPresets.map((p) => (
                    <li key={p.id}>
                      <div className="clip-process-filter-preset-title-wrap">
                        {presetRenameId === p.id ? (
                          <input
                            type="text"
                            className="clip-process-filter-preset-rename-input"
                            value={presetRenameDraft}
                            autoFocus
                            aria-label="筛选名称"
                            onChange={(e) => setPresetRenameDraft(e.target.value)}
                            onBlur={() => commitPresetRename()}
                            onClick={(e) => e.stopPropagation()}
                            onKeyDown={(e) => {
                              if (isComposingKeyboardEvent(e.nativeEvent)) return;
                              if (e.key === "Enter") {
                                e.preventDefault();
                                commitPresetRename();
                              } else if (e.key === "Escape") {
                                e.preventDefault();
                                e.stopPropagation();
                                cancelPresetRename();
                              }
                            }}
                          />
                        ) : (
                          <span className="clip-process-filter-preset-title">
                            {getProcessFilterPresetDisplayLabel(p)}
                          </span>
                        )}
                      </div>
                      <div className="clip-process-filter-preset-actions">
                        {presetRenameId !== p.id ? (
                          <button
                            type="button"
                            className="clip-process-filter-preset-icon-btn"
                            title="重命名"
                            aria-label={`重命名筛选「${getProcessFilterPresetDisplayLabel(p)}」`}
                            disabled={!processPresetReady || processPresetSaving}
                            onMouseDown={(e) => e.preventDefault()}
                            onClick={() => beginPresetRename(p)}
                          >
                            <ClipListItemFaIcon glyph={faLightEdit} className="clip-process-filter-preset-icon-btn-icon" />
                          </button>
                        ) : null}
                        <button
                          type="button"
                          className="clip-process-filter-preset-icon-btn clip-process-filter-preset-icon-btn--danger"
                          title="删除"
                          aria-label={`删除筛选「${getProcessFilterPresetDisplayLabel(p)}」`}
                          disabled={!processPresetReady || processPresetSaving}
                          onMouseDown={(e) => e.preventDefault()}
                          onClick={() => removeCustomProcessFilterPreset(p.id)}
                        >
                          <ClipListItemFaIcon glyph={faLightTrashAlt} className="clip-process-filter-preset-icon-btn-icon" />
                        </button>
                      </div>
                    </li>
                  ))}
                </ul>
              )}
            </div>
            <div className="clip-process-filter-editor-section">
              <div className="clip-filter-title">来源进程（多选）</div>
              <div className="clip-process-filter-exe-scroll">
                {processCatalog.length === 0 && !processCatalogLoadError ? (
                  <p className="clip-process-filter-editor-muted">暂无历史进程数据</p>
                ) : (
                  processCatalog.map((row) => (
                    <label key={row.exeName} className="clip-process-filter-exe-row">
                      <input
                        type="checkbox"
                        checked={editorSelectedExes.has(row.exeName)}
                        onChange={() => toggleEditorExe(row.exeName)}
                      />
                      <IconControl
                        file={row.exePath?.trim() ? row.exePath : undefined}
                        proc={row.exePath?.trim() ? undefined : row.exeName}
                        size={16}
                      />
                      <span>{row.exeName}</span>
                      <span className="clip-process-filter-exe-meta">
                        {row.itemCount} 条 · {row.lastSeen.slice(0, 10)}
                      </span>
                    </label>
                  ))
                )}
              </div>
              <label className="clip-process-filter-foreground">
                <input
                  type="checkbox"
                  checked={editorIncludeForeground}
                  onChange={(e) => setEditorIncludeForeground(e.target.checked)}
                />
                包含前台（foreground）
              </label>
            </div>
            <div className="clip-clear-dialog-actions">
              <button type="button" className="clip-clear-dialog-btn" onClick={() => closeProcessFilterEditor()}>
                取消
              </button>
              <button type="button" className="clip-clear-dialog-btn" disabled={!processPresetReady || processPresetSaving}
                onClick={() => saveProcessFilterPreset()}>
                保存并启用
              </button>
            </div>
          </div>
        </div>
      )}
      {filterTabsEditorOpen && (
        <div
          className="clip-clear-dialog-overlay"
          role="presentation"
          onClick={() => closeFilterTabsEditor()}
        >
          <div
            className="clip-clear-dialog clip-filter-tabs-editor"
            role="dialog"
            aria-modal="true"
            aria-labelledby="clip-filter-tabs-editor-title"
            onClick={(e) => e.stopPropagation()}
          >
            <div id="clip-filter-tabs-editor-title" className="clip-clear-dialog-title">
              自定义分类标签
            </div>
            <p className="clip-clear-dialog-desc">
              增删、改名、改类型与排序。置顶分栏仍由「单独显示置顶项」控制。进程筛选与分类正交，互不影响。
            </p>
            <SettingsFilterTabsEditor
              value={filterTabsEditorValue}
              onChange={setFilterTabsEditorValue}
              ariaLabel="分类标签"
            />
            {filterTabsEditorError ? (
              <p className="clip-process-filter-editor-error" role="alert">
                {filterTabsEditorError}
              </p>
            ) : null}
            <div className="clip-clear-dialog-actions">
              <button
                type="button"
                className="clip-clear-dialog-btn"
                disabled={filterTabsEditorSaving}
                onClick={() => closeFilterTabsEditor()}
              >
                取消
              </button>
              <button
                type="button"
                className="clip-clear-dialog-btn"
                disabled={filterTabsEditorSaving}
                onClick={() => void saveFilterTabsEditor()}
              >
                {filterTabsEditorSaving ? "保存中…" : "保存"}
              </button>
            </div>
          </div>
        </div>
      )}
    </>
  );
}
