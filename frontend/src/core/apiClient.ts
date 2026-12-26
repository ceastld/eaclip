import {
  formatProdBackendUnreachableMessage,
  getApiBase,
  getLocalApiPortForProduction,
  isDevApiPortOverrideActive
} from "./localBackendEndpoint";
import { callHost, tryBridgeOrHttp } from "../bridge/hostClient";
import { HostBridgeMethods } from "../bridge/methods";
import { MOBILE_SYNC_UI_VISIBLE } from "./mobileSyncFeature";
import { syncWindowBackgroundImageFromPath } from "./clipWindowBackgroundImage";
import { applyUiThemeModeToDocument, readThemeDomRevision, type UiThemeMode } from "./uiThemeMode";
import type { SettingsFormEditorKind } from "./settingsFormEditor";

/** UTF-16 indices into `highlightedText` for search hits; `end` is exclusive. */
export interface ClipHighlightHitRange {
  start: number;
  end: number;
}

export interface ClipAppInfoDto {
  clipHost: {
    fileVersion?: string | null;
    assemblyVersion?: string | null;
    isDebugConfiguration?: boolean;
    runtime?: string | null;
  };
  quicker: {
    connected: boolean;
    pipe?: string;
    protocolVersion?: number;
    quickerVersion?: string | null;
    pluginVersion?: string | null;
    hint?: string;
    error?: string;
  };
}

/** Matches ClipHost <c>GET /api/health/latest-log</c>. */
export interface ClipLatestLogDto {
  path: string;
  text: string;
  truncated: boolean;
}

/** Matches ClipHost <c>GET /api/health/data-paths</c>. */
export interface ClipDataPathsDto {
  dataRoot: string;
  /** Missing original database folder to retry on the next launch. */
  fallbackFrom?: string | null;
  builtInDefaultDataRoot: string;
  sidecarDirectory: string;
  sidecarFilePath: string;
  sidecarOverridePath: string;
  logFolder: string;
  envOverrideActive: boolean;
  /** Rust's detected original data directory; switching reuses its existing database. */
  legacyDataRoot?: string | null;
  legacyDataError?: string | null;
  legacyDataRootActive?: boolean;
  storageFormat?: "csharp-documents" | "rust-relational";
}

export interface FifoPasteStatusDto {
  armed: boolean;
  remainingIds: string[];
  remainingCount: number;
  totalCount: number;
  nextId?: string | null;
  nextSummary?: string | null;
}

/** Pending deferred clip clear (server hides items until commit or cancel). */
export interface ClipDeferredClearState {
  clearId: string;
  mode: "all" | "nonTop";
  itemCount: number;
  delayMs: number;
  expiresAtUnixMs: number;
}

export interface ClipItemDto {
  id: string;
  title: string;
  summary: string;
  displayText: string;
  highlightedText: string;
  /** Present when list row is a search snippet with hits; indices match `highlightedText`. */
  highlightHitRanges?: ClipHighlightHitRange[];
  fileCount: number;
  filePaths: string[];
  isTop: boolean;
  kind: string;
  sourceProcessName: string;
  createTime: string;
  lastAccess?: string;
  hasDetails: boolean;
  /** Server: on-disk image file size for ImageClipItem list rows (bytes). */
  imageSizeBytes?: number | null;
  /** Server: full plain-text scalar count for text-like rows; list preview fields may be truncated. */
  textLength?: number | null;
  imRichOrigin?: string | null;
  imRichSegments?: ImRichSegmentDto[];
  /** Structured Quicker action-steps preview (legacy StepPreviewLines + stats). */
  stepPresentation?: QuickerActionStepsPresentationDto | null;
}

export interface ClipItemDetailDto {
  id: string;
  title: string;
  summary: string;
  kind: string;
  createTime: string;
  isTop: boolean;
  sourceProcessName: string;
  fileCount: number;
  filePaths: string[];
  rawJson: string;
  /** Opaque content revision returned by ClipHost for stale-editor protection. */
  revision?: string;
  /** Plain text when item is text-like (maps to server bodyText). */
  bodyText?: string | null;
  htmlData?: string | null;
  /** CF_HTML SourceURL when present; htmlData retains the original envelope and context. */
  htmlSourceUrl?: string | null;
  qqRichText?: string | null;
  /** Same as list row `textLength` (full bodyText scalar count). */
  textLength?: number | null;
  /** IM origin token for QQRichTextItem: qq | wechat | wework */
  imRichOrigin?: string | null;
  /** Parsed IM rich segments (text + inline images). */
  imRichSegments?: ImRichSegmentDto[];
}

export type ImRichSegmentKind = "text" | "image" | "file" | "placeholder";

export interface ImRichSegmentDto {
  kind: ImRichSegmentKind;
  text?: string | null;
  path?: string | null;
}

export interface ClipItemPatchRequest {
  /** Optional for compatibility with older hosts and callers. */
  expectedRevision?: string;
  title?: string | null;
  bodyText?: string | null;
  htmlData?: string | null;
  htmlSourceUrl?: string | null;
  qqRichText?: string | null;
  /** Replaces server-side file path list for FileClipItem only; does not delete files on disk. */
  filePaths?: string[];
}

export interface ClipFileInfoDto {
  path: string;
  name: string;
  exists: boolean;
  sizeBytes: number | null;
  sizeText: string;
}

export interface FaVectorDto {
  path: string;
  width: number;
  height: number;
  fill: string;
  icon: string;
  style: string;
}

export interface ClipListResponse {
  items: ClipItemDto[];
  hits?: ClipSearchHitDto[];
  total: number;
  skip: number;
  take: number;
  hasMore: boolean;
  nextSkip: number;
}

export interface ClipSearchHitDto {
  id: string;
  highlightedText?: string | null;
  highlightHitRanges?: ClipHighlightHitRange[];
}

export type ClipListProjection = "full" | "idsMatch";

export interface MultiPasteRequest {
  ids: string[];
  mode: "selection" | "ascending" | "descending";
  sourceHandle?: number;
}

export interface ClipIdsRequest {
  ids: string[];
}

export type ClipPinOverlayProviderApi = "snipaste" | "pixpin";

export interface ClipPinOverlayRequest {
  ids: string[];
  provider: ClipPinOverlayProviderApi;
}

/** Matches ClipHost <c>GET /api/clip/pin-overlay/status</c> (camelCase JSON). */
export interface ClipPinOverlayStatusDto {
  snipasteAvailable: boolean;
  pixPinAvailable: boolean;
}

export interface RevealFileRequest {
  target: "file" | "folder";
}

export interface OpenClipPathRequest {
  path: string;
}

export interface OpenShellUriRequest {
  uri: string;
}

/** Matches ClipHost <c>GET /api/clip/path-existence</c>. */
export interface ClipPathExistenceDto {
  ok: boolean;
  exists: boolean;
}

export interface DistinctRequest {
  scope: "all" | "selected";
  ids?: string[];
}

export interface AddClipTextRequest {
  text: string;
  /** When true, each non-empty line becomes one clip item (matches WPF SplitToList behavior). */
  lineByLine: boolean;
}

export interface CountResultResponse {
  ok: boolean;
  count: number;
  /** Present for `POST …/add-text` — ids of new clipboard rows in creation order. */
  createdIds?: string[];
}

/** Matches server <c>ClipProcessFilterSpec</c>; OR semantics on <c>includeExeNames</c> (literal <c>foreground</c> allowed). */
export interface ClipProcessFilterSpecDto {
  includeExeNames: string[];
}

export interface ClipSourceProcessOptionDto {
  exeName: string;
  lastSeen: string;
  itemCount: number;
  /** Resolved full exe path when the host has recorded it (clipboard foreground capture). */
  exePath?: string | null;
}

export interface ClipListRequest {
  query: string;
  type: string;
  filterItem?: ClipFilterItemDto;
  skip: number;
  take: number;
  sortType?: number;
  usageFilter?: number;
  createTimeFilter?: number;
  createTimeFilterStart?: string;
  createTimeFilterEnd?: string;
  createTimeFilterDate?: string;
  processFilter?: ClipProcessFilterSpecDto;
  projection?: ClipListProjection;
}

export interface ClipFilterItemDto {
  id?: string;
  /** Empty means the UI derives a localized name from the filter type. */
  displayName: string;
  type: string;
  itemType: number;
  starType: number;
  icon?: string;
}

export interface ClipFilterViewDto {
  items: ClipFilterItemDto[];
  sortType: number;
  usageFilter: number;
  createTimeFilter: number;
  createTimeFilterStart: string;
  createTimeFilterEnd: string;
  createTimeFilterDate: string;
}

export interface ClipListAdvancedFilterDto {
  sortType: number;
  usageFilter: number;
  createTimeFilter: number;
  createTimeFilterStart?: string;
  createTimeFilterEnd?: string;
  createTimeFilterDate?: string;
}

export interface ClipConfigDto {
  clipMonitorOn: boolean;
  usingNumberKeyToPaste: boolean;
  maxItemSize: number;
  /** Live non-pinned count (subject to maxItemSize). Read-only from host GET. */
  nonPinnedItemCount?: number;
  /** Live pinned count (excluded from maxItemSize). Read-only from host GET. */
  pinnedItemCount?: number;
  allowDuplicateCopy: boolean;
  showCopyMessage: boolean;
  uiThemeMode: "auto" | "light" | "dark" | "custom";
  /** Rust native UI preference; older C# hosts omit this field. */
  uiLanguage?: "system" | "zh-CN" | "en";
  /** 1 = single-click paste, 2 = copy on click + paste on double-click, 3 = double-click paste only */
  clipListExecuteMode?: number;
  /** Web clipboard: separate pinned (置顶) tab / column mode */
  clipListSeparatePinnedUi?: boolean;
  /** Web clipboard filter overlay: sort by max(create time, last paste/access time). */
  autoSortAfterPaste?: boolean;
  /** Web clipboard list: show image hover preview when mouse is over a thumbnail (default off). */
  clipListImageHoverPreviewEnabled?: boolean;
  /** Web clipboard list: max height (px) for inline image thumbnails (default 160). */
  clipListImagePreviewMaxHeightPx?: number;
  /** Web clipboard list row density: compact (default) or relaxed spacing inside rows. */
  clipListLayoutDensity?: "compact" | "relaxed";
  /** Derived from the active appearance slot (standard row vs content-first). */
  clipListDisplayMode?: "standard" | "minimal";
  /** Active list appearance slot: built-in standard / simple, or custom. */
  clipListAppearanceSlot?: "standard" | "simple" | "custom";
  /** Persisted custom slot; kept when switching back to a built-in. */
  clipListCustomAppearance?: {
    chrome?: "rounded" | "hairline" | "flush";
    layout?: "standard" | "minimal";
    showProcess?: boolean;
    showTime?: boolean;
    hoverActions?: string[];
  };
  /** ClipHost clipboard window: edge snap / auto-hide when inactive. */
  enableEdgeHide?: boolean;
  /** ClipHost dismiss behavior: hide, edgeHide, or fold. */
  dismissBehavior?: "hide" | "edgeHide" | "fold";
  /** ClipHost clipboard window: no-focus keyboard routing; when false, show activates and focuses search. */
  enableNoFocusMode?: boolean;
  /** Persisted “run as administrator” toggle (same source as settings form system tab). */
  runAsAdministrator?: boolean;
  /** Effective cold-start elevation intent (DEBUG needs env opt-in, see coldStartElevationSuppressed). */
  runAsAdministratorEffective?: boolean;
  /** Current process elevated (read-only). */
  processElevated?: boolean;
  /** ClipHost debug build (read-only). */
  isDebugConfiguration?: boolean;
  /** User enabled admin in settings but cold-start elevation is still skipped by policy. */
  coldStartElevationSuppressed?: boolean;
  /** WPF-style #AARRGGBB; Web shell derives CSS variables from background + foreground. */
  windowBackground?: string;
  fontForeground?: string;
  /** Local image path; Web UI loads via `/clip/ui/window-background-image`. */
  windowBackgroundImage?: string;
  /** Background/theme mix 0–100 (GlobalConfig). */
  windowBackgroundBlend?: number;
  /** Frosted-glass backdrop blur when a background image is set (GlobalConfig). */
  windowBackgroundFrostedGlass?: boolean;
}

export interface ConfigCatalogItemDto {
  id: string;
  label: string;
}

export interface ConfigCatalogResponse {
  configs: ConfigCatalogItemDto[];
}

export interface ConfigFormFieldDto {
  key: string;
  label: string;
  description: string;
  group: string;
  inputType: "boolean" | "number" | "text" | "enum" | "folder";
  /** Server-driven editor override; mirrors C# `SettingsFormEditorKind` JSON tokens. */
  formEditor?: SettingsFormEditorKind;
  order: number;
  min?: number;
  max?: number;
  step?: number;
  /** Preset values for formEditor=numberPresets */
  presets?: number[];
  options: string[];
  selectionItems: SelectionItemDto[];
  /** When true (or folder type), control uses full row width; otherwise text/number/select are capped. */
  stretchControl?: boolean;
  value: boolean | number | string | null;
}

export interface SelectionItemDto {
  key: string;
  name: string;
  des: string;
}

export interface ConfigFormResponse {
  configId: string;
  configLabel: string;
  fields: ConfigFormFieldDto[];
  messages?: ConfigFormMessageDto[];
}

export interface ConfigFormUpdateRequest {
  values: Record<string, boolean | number | string | null>;
}

export interface ConfigFormMessageDto {
  level: "info" | "warning" | string;
  text: string;
  fieldKey?: string | null;
}

export interface FolderPickRequest {
  initialPath?: string | null;
}

export interface FolderPickResponse {
  path: string | null;
  cancelled: boolean;
}

export interface PathsPickRequest {
  initialPath?: string | null;
}

export interface PathsPickResponse {
  paths: string[];
  cancelled: boolean;
}

export interface FavorAddPathsRequest {
  paths: string[];
  parentId?: string | null;
}

export interface FavorAddFolderRequest {
  title: string;
  parentId?: string | null;
}

export interface FavorAddTextItemsRequest {
  text: string;
  lineByLine: boolean;
  parentId?: string | null;
}

export interface FavorAddLinkRequest {
  parentId?: string | null;
}

export interface FavorAddFromClipboardRequest {
  parentId?: string | null;
  optionKey?: string | null;
}

export interface FavorClipboardPasteOptionDto {
  key: string;
  label: string;
}

export interface FavorClipboardPasteOptionsResponse {
  options: FavorClipboardPasteOptionDto[];
}

export interface FavorItemDto {
  id: string;
  parentId: string;
  title: string;
  summary: string;
  kind: string;
  isFolder: boolean;
  childrenCount: number;
  createTime: string;
  updateTime: string;
  sourceProcessName?: string;
  fileCount?: number;
  filePaths?: string[];
  textLength?: number | null;
  imRichOrigin?: string | null;
  imRichSegments?: ImRichSegmentDto[];
}

export interface QuickerStepLineDto {
  icon: string;
  title: string;
  summary: string;
  displayText: string;
  summarySuffix: string;
  disabled: boolean;
}

export interface QuickerActionStepsSummaryDto {
  stepCount: number;
  variableCount: number;
  statsLabel: string;
  previewText: string;
  primaryIcon: string;
}

export interface QuickerActionStepsPresentationDto {
  stepCount: number;
  variableCount: number;
  statsLabel: string;
  previewText: string;
  primaryIcon: string;
  previewLines: QuickerStepLineDto[];
}

export interface QuickerActionMetadataDto {
  actionId: string;
  title: string;
  description: string;
  icon: string;
}

export interface FavorItemDetailDto {
  id: string;
  parentId: string;
  title: string;
  summary: string;
  kind: string;
  isFolder: boolean;
  children: string[];
  createTime: string;
  updateTime: string;
  rawJson: string;
  /** Opaque favorite content revision for stale-editor protection. */
  revision?: string;
  bodyText?: string | null;
  htmlData?: string | null;
  htmlSourceUrl?: string | null;
  qqRichText?: string | null;
  filePaths?: string[];
  actionId?: string | null;
  actionTitle?: string | null;
  executeParam?: string | null;
  stepData?: string | null;
  command?: string | null;
  linkUrl?: string | null;
  linkTitle?: string | null;
  imRichOrigin?: string | null;
  imRichSegments?: ImRichSegmentDto[];
  stepPresentation?: QuickerActionStepsPresentationDto | null;
  actionIcon?: string | null;
}

export interface FavorListRequest {
  query: string;
  skip: number;
  take: number;
  parentId?: string;
  includeFolders?: boolean;
  projection?: ClipListProjection;
}

export interface FavorSearchHitDto {
  id: string;
}

export interface FavorListResponse {
  items: FavorItemDto[];
  hits?: FavorSearchHitDto[];
  total: number;
  skip: number;
  take: number;
  hasMore: boolean;
  nextSkip: number;
}

export interface FavorTreeResponse {
  rootItems: string[];
  items: Record<string, FavorItemDto>;
}

export interface FavorCloudSyncStatusDto {
  slotId: string;
  status: number | string;
  localRev: number;
  cloudRev: number;
  localCount: number;
  cloudCount: number;
  cloudUpdatedAtUtc?: string | null;
  message: string;
}

export interface FavorCloudSyncStatusResponse {
  rpcConnected: boolean;
  hint?: string;
  error?: string;
  status?: FavorCloudSyncStatusDto;
  cloudSyncHostEnabled?: boolean;
  cloudSyncDisabledReason?: string;
  autoSyncEnabled?: boolean;
  lastAutoSyncUtc?: string | null;
  /** Tauri coexistence transport; never implies Quicker RPC. */
  backend?: string;
}

export interface FavorCloudSyncResultResponse {
  slotId: string;
  success: boolean;
  message: string;
  changeReport?: CloudSyncSessionReportDto | null;
}

export interface CloudSyncChangeEntryDto {
  kind: string;
  slotId: string;
  favorId: string;
  label: string;
}

export interface CloudSyncSessionReportDto {
  pulledDeletions: CloudSyncChangeEntryDto[];
  pulledItems: CloudSyncChangeEntryDto[];
  pushedDeletions: CloudSyncChangeEntryDto[];
  pushedItems: CloudSyncChangeEntryDto[];
  summary: string;
  hasChanges?: boolean;
}

export interface FavorCloudCleanupResultResponse {
  slotId: string;
  success: boolean;
  legacyPurged: boolean;
  deletionsPushed: number;
  orphansRemoved: number;
  orphansRemoveFailed: number;
  liveRefreshed: number;
  localMetaPurged: number;
  message: string;
}

export interface FavorCloudPurgeResultResponse {
  slotId: string;
  success: boolean;
  manifestSlotsRemoved: number;
  dataKeysDeleted: number;
  dataKeysDeleteFailed: number;
  localMetaSlotsRemoved: number;
  message: string;
}

export interface FavorCloudSyncProgressResponse {
  active: boolean;
  operation: string;
  phase: string;
  message: string;
  current: number;
  total: number;
  elapsedMs: number;
}

export interface CloudSyncLogEntryDto {
  utc: string;
  level: string;
  phase: string;
  message: string;
  slotId: string;
}

export interface FavorCloudSyncLogsResponse {
  logFilePath: string;
  entries: CloudSyncLogEntryDto[];
}

export interface HealthCloudSyncProbeResponse {
  ok?: boolean;
  rpcConnected?: boolean;
  protocolVersion?: number;
  cloudSyncSupported?: boolean;
  manifestKey?: string;
  manifestFound?: boolean;
  manifestLength?: number;
  cloudError?: string | null;
  hint?: string | null;
  error?: string | null;
  backend?: string;
  folderReady?: boolean;
  registeredSlots?: string[];
}

export interface FavorEditRequest {
  /** Optional for compatibility with older hosts and callers. */
  expectedRevision?: string;
  title?: string;
  /** Legacy alias for bodyText on text items. */
  content?: string;
  bodyText?: string;
  htmlData?: string;
  htmlSourceUrl?: string;
  qqRichText?: string;
  filePaths?: string[];
  executeParam?: string;
  stepData?: string;
  command?: string;
  linkUrl?: string;
  linkTitle?: string;
}

export interface FavoritePasteRequest {
  sourceHandle?: number;
}

export interface FavorFolderOptionDto {
  id: string;
  title: string;
  /** Nesting depth for hierarchical indent in folder pickers (0 = root). */
  depth?: number;
  /** Ancestor titles joined by " / " (optional display hint). */
  pathLabel?: string;
}

export interface CollectDraftDetailResponse {
  detail: FavorItemDetailDto;
  folderChoices: FavorFolderOptionDto[];
}

export interface CollectDraftCommitRequest {
  parentId: string;
  title: string;
  content: string;
  icon?: string | null;
  insertIndex: number;
}

export interface PanelAppearanceDto {
  panelStyle: string;
  windowBackground: string;
  fontColor: string;
  defaultClickAction: string;
  folderDefaultClickAction: string;
  fileDefaultClickAction: string;
  bigIconWidth: number;
  bigIconHeight: number;
  bigIconFontSize: number;
  smallIconFontSize: number;
  smallWidth: number;
  smallMinHeight: number;
  onlyIconSize: number;
}

export interface PanelItemDto {
  id: string;
  title: string;
  icon?: string | null;
  isFolder: boolean;
  kind: string;
  summary: string;
}

export interface PanelReorderRequest {
  folderId: string;
  orderedChildIds: string[];
}

export interface PanelMoveRequest {
  itemId: string;
  targetFolderId: string;
  beforeItemId?: string | null;
}

export interface PanelContextMenuRequest {
  favorId: string;
  folderId?: string | null;
  itemId?: string | null;
  screenX: number;
  screenY: number;
}

export interface PanelCatalogEntryDto {
  favorItemId: string;
  title: string;
  icon?: string | null;
}

export interface PanelCatalogResponse {
  panels: PanelCatalogEntryDto[];
}

export type PanelLayoutMode = "single" | "multiRoot";

export interface PanelNavEntryDto {
  favorItemId: string;
  title: string;
  icon?: string | null;
  children?: PanelNavEntryDto[];
}

export interface PanelLayoutResponse {
  mode: PanelLayoutMode;
  defaultFavorItemId: string;
  rootTitle: string;
  rootIcon?: string | null;
  showPanelHomeNav: boolean;
  navEntries: PanelNavEntryDto[];
  /** Root-level non-folder favorites (no parent directory). */
  detachedOrphansCount: number;
}

export interface PanelBehaviorDto {
  doubleClickClose: boolean;
}

export interface PanelPageResponse {
  rootFavorId: string;
  currentFavorId: string;
  parentFolderId?: string | null;
  title: string;
  canGoBack: boolean;
  behavior: PanelBehaviorDto;
  appearance: PanelAppearanceDto;
  items: PanelItemDto[];
  canReorderChildren?: boolean;
}

export interface PanelInvokeRequest {
  sourceWindowHandle?: number;
}

export interface PanelInvokeResponse {
  action: string;
  navigateFolderId?: string | null;
}

/** Must match AspNetApiHostedService.ClipWebSessionHeaderName */
export const ClipWebSessionHeaderName = "X-IntelliTools-Clip-Session";

let clipSessionIdForRequests: string | null = null;
let clipSessionRefCount = 0;
let clipSessionGeneration = 0;
let clipSessionCreateInFlight: Promise<string> | null = null;

function newClipWebSessionId(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID().replace(/-/g, "");
  }
  return `s${Date.now().toString(16)}${Math.random().toString(16).slice(2, 10)}`;
}

/** Binds list/search requests to a server-side clipboard web session (see POST /clip/web-sessions). */
export function setClipSessionId(sessionId: string | null): void {
  clipSessionIdForRequests = sessionId;
}

export function getClipSessionId(): string | null {
  return clipSessionIdForRequests;
}

/**
 * C# `GetPagedItems` only requires a non-empty webSessionId (not a registered session).
 * Mint a client id immediately so the clipboard list is not blocked on `createWebSession`.
 */
export function ensureClipWebSessionId(): string {
  if (!clipSessionIdForRequests) {
    setClipSessionId(newClipWebSessionId());
  }
  return clipSessionIdForRequests as string;
}

function registerClipWebSessionWithHost(generation: number): void {
  if (clipSessionCreateInFlight) {
    return;
  }
  clipSessionCreateInFlight = clipApi
    .createWebSession()
    .then(({ sessionId }) => {
      if (!sessionId) {
        return ensureClipWebSessionId();
      }
      if (clipSessionRefCount <= 0 || generation !== clipSessionGeneration) {
        void clipApi.deleteWebSession(sessionId).catch(() => undefined);
        return ensureClipWebSessionId();
      }
      setClipSessionId(sessionId);
      return sessionId;
    })
    .catch(() => ensureClipWebSessionId())
    .finally(() => {
      clipSessionCreateInFlight = null;
    });
}

/**
 * Clipboard + favorites stay mounted together (KeepAlive) and React StrictMode
 * remounts effects. Refcount the process-wide web session so the first unmount
 * does not delete it while the other page (or the remount) still needs it.
 *
 * Must not await host `createWebSession`: a hung RPC (Vite proxy / WebView connection
 * limit) previously blocked every list load and left 总数: 0.
 */
export async function acquireSharedClipWebSession(): Promise<string> {
  clipSessionRefCount += 1;
  const id = ensureClipWebSessionId();
  registerClipWebSessionWithHost(clipSessionGeneration);
  return id;
}

/** Drop a hung create so the next acquire can start a fresh RPC. */
export function resetHungClipWebSessionCreate(): void {
  clipSessionCreateInFlight = null;
}

export function releaseSharedClipWebSession(): void {
  if (clipSessionRefCount <= 0) {
    return;
  }
  clipSessionRefCount -= 1;
  if (clipSessionRefCount > 0) {
    return;
  }
  clipSessionGeneration += 1;
  clipSessionCreateInFlight = null;
  const sessionId = clipSessionIdForRequests;
  setClipSessionId(null);
  if (sessionId) {
    void clipApi.deleteWebSession(sessionId).catch(() => undefined);
  }
}

function createUtf8JsonBody(payload: unknown): Blob {
  const json = JSON.stringify(payload);
  const bytes = new TextEncoder().encode(json);
  return new Blob([bytes], { type: "application/json; charset=utf-8" });
}

/** Prefer JSON `message` / ProblemDetails fields from error response bodies. */
function formatHttpErrorBody(status: number, text: string): string {
  const trimmed = text.trim();
  if (!trimmed) {
    return `HTTP ${status}`;
  }
  if (trimmed.startsWith("{")) {
    try {
      const j = JSON.parse(trimmed) as {
        message?: string;
        Message?: string;
        title?: string;
        detail?: string;
      };
      const msg = (typeof j.message === "string" && j.message.trim() ? j.message : j.Message)?.trim();
      if (msg) {
        return msg;
      }
      if (typeof j.title === "string" && j.title.trim()) {
        return j.detail?.trim() ? `${j.title.trim()}: ${j.detail.trim()}` : j.title.trim();
      }
    } catch {
      // use raw body
    }
  }
  return trimmed;
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  try {
    const body = init?.body;
    const isFormData = typeof FormData !== "undefined" && body instanceof FormData;
    const headers: Record<string, string> = {
      Accept: "application/json",
      ...(init?.headers as Record<string, string> | undefined)
    };
    if (!isFormData) {
      headers["Content-Type"] = "application/json; charset=utf-8";
    }
    if (clipSessionIdForRequests) {
      headers[ClipWebSessionHeaderName] = clipSessionIdForRequests;
    }

    const response = await fetch(`${getApiBase()}${path}`, {
      ...init,
      headers
    });

    if (!response.ok) {
      const text = await response.text();
      throw new Error(formatHttpErrorBody(response.status, text));
    }

    if (response.status === 204) {
      return undefined as T;
    }

    const text = await response.text();
    if (!text || !text.trim()) {
      return undefined as T;
    }

    return JSON.parse(text) as T;
  } catch (err) {
    const message = (err as Error)?.message ?? "";
    if (message.includes("Failed to fetch")) {
      throw new Error(
        import.meta.env.DEV
          ? isDevApiPortOverrideActive()
            ? `无法连接后端（直连 127.0.0.1:${getLocalApiPortForProduction()}），请确认 EaClip 在该端口已启动。`
            : `无法连接后端（Vite 已将 /api 代理到 127.0.0.1:${getLocalApiPortForProduction()}），请确认 EaClip 已启动。`
          : formatProdBackendUnreachableMessage()
      );
    }
    throw err;
  }
}

let storedClipAppearanceRevision = 0;

export function readStoredClipAppearanceRevision(): number {
  return storedClipAppearanceRevision;
}

export function applyStoredClipAppearance(config: ClipConfigDto): UiThemeMode {
  storedClipAppearanceRevision += 1;
  const mode = applyUiThemeModeToDocument(config.uiThemeMode, {
    windowBackground: config.windowBackground,
    fontForeground: config.fontForeground
  });
  syncWindowBackgroundImageFromPath(config.windowBackgroundImage, document.documentElement, {
    blend: config.windowBackgroundBlend,
    frostedGlass: config.windowBackgroundFrostedGlass
  });
  return mode;
}

let pendingFolderPick: Promise<FolderPickResponse> | null = null;

export const clipApi = {
  createWebSession(pendingClipId?: string): Promise<{ sessionId: string }> {
    return callHost<{ sessionId: string }>(
      HostBridgeMethods.ClipWebSessionCreate,
      pendingClipId ? { pendingClipId } : undefined
    );
  },
  createFavorEditWebSession(pendingFavorId: string): Promise<{ sessionId: string }> {
    return callHost<{ sessionId: string }>(HostBridgeMethods.ClipWebSessionCreate, { pendingFavorId });
  },
  createUnknownFavorWebSession(): Promise<{ sessionId: string }> {
    return callHost<{ sessionId: string }>(HostBridgeMethods.ClipWebSessionCreate, { pendingFavorUnknown: true });
  },
  deleteWebSession(sessionId: string): Promise<void> {
    return callHost<void>(HostBridgeMethods.ClipWebSessionDelete, { sessionId });
  },
  imageUrl(id: string): string {
    return `${getApiBase()}/clip/items/${encodeURIComponent(id)}/image`;
  },
  localImageUrl(path: string): string {
    return `${getApiBase()}/clip/local-image?path=${encodeURIComponent(path)}`;
  },
  favoriteImageUrl(id: string): string {
    return `${getApiBase()}/clip/favorites/${encodeURIComponent(id)}/image`;
  },
  fileIconUrl(filePath?: string, proc?: string, spec?: string): string {
    const p = proc?.trim();
    if (p) {
      return `${getApiBase()}/clip/file-icon?proc=${encodeURIComponent(p)}`;
    }
    const s = spec?.trim();
    if (s) {
      return `${getApiBase()}/clip/file-icon?spec=${encodeURIComponent(s)}`;
    }
    if (!filePath) {
      return `${getApiBase()}/clip/file-icon`;
    }
    return `${getApiBase()}/clip/file-icon?path=${encodeURIComponent(filePath)}`;
  },
  faVector(spec: string): Promise<FaVectorDto> {
    return request<FaVectorDto>(`/icons/fa-vector?spec=${encodeURIComponent(spec)}`);
  },
  health(): Promise<{
    ok: boolean;
    ts: string;
    processElevated?: boolean;
    runAsAdministrator?: boolean;
    runAsAdministratorEffective?: boolean;
    coldStartElevationSuppressed?: boolean;
    isDebugConfiguration?: boolean;
  }> {
    return request<{
      ok: boolean;
      ts: string;
      processElevated?: boolean;
      runAsAdministrator?: boolean;
      runAsAdministratorEffective?: boolean;
      coldStartElevationSuppressed?: boolean;
      isDebugConfiguration?: boolean;
    }>("/health");
  },
  appInfo(): Promise<ClipAppInfoDto> {
    return request<ClipAppInfoDto>("/health/app-info");
  },
  getDataPaths(): Promise<ClipDataPathsDto> {
    return request<ClipDataPathsDto>("/health/data-paths");
  },
  getLatestLog(): Promise<ClipLatestLogDto> {
    return request<ClipLatestLogDto>("/health/latest-log");
  },
  list(
    query: string,
    type: ClipListRequest["type"],
    skip: number,
    take: number,
    filterItem?: ClipFilterItemDto | null,
    advancedFilter?: ClipListAdvancedFilterDto | null,
    processFilter?: ClipProcessFilterSpecDto | null,
    projection: ClipListProjection = "full"
  ): Promise<ClipListResponse> {
    const payload: ClipListRequest = {
      query,
      type,
      skip,
      take,
      filterItem: filterItem ?? undefined,
      sortType: advancedFilter?.sortType,
      usageFilter: advancedFilter?.usageFilter,
      createTimeFilter: advancedFilter?.createTimeFilter,
      createTimeFilterStart: advancedFilter?.createTimeFilterStart,
      createTimeFilterEnd: advancedFilter?.createTimeFilterEnd,
      createTimeFilterDate: advancedFilter?.createTimeFilterDate,
      processFilter: processFilter?.includeExeNames?.length ? processFilter : undefined,
      projection
    };
    return callHost<ClipListResponse>(HostBridgeMethods.ClipItemsSearch, {
      webSessionId: clipSessionIdForRequests,
      ...payload
    });
  },
  getClipItemsByIds(ids: string[]): Promise<ClipItemDto[]> {
    if (ids.length === 0) {
      return Promise.resolve([]);
    }
    return callHost<ClipItemDto[]>(HostBridgeMethods.ClipItemsGetByIds, { ids });
  },
  getSourceProcesses(): Promise<ClipSourceProcessOptionDto[]> {
    return callHost<ClipSourceProcessOptionDto[]>(HostBridgeMethods.ClipSourceProcessesList);
  },
  searchSettingsProcessOptions(query?: string, limit = 50): Promise<ClipSourceProcessOptionDto[]> {
    return callHost<ClipSourceProcessOptionDto[]>(HostBridgeMethods.SettingsProcessOptionsSearch, {
      q: query?.trim() || undefined,
      limit
    });
  },
  detail(id: string): Promise<ClipItemDetailDto> {
    return callHost<ClipItemDetailDto>(HostBridgeMethods.ClipItemsDetailGet, { id });
  },
  patchItem(id: string, payload: ClipItemPatchRequest): Promise<ClipItemDetailDto> {
    return callHost<ClipItemDetailDto>(HostBridgeMethods.ClipItemsPatch, { id, ...payload });
  },
  files(id: string): Promise<ClipFileInfoDto[]> {
    return callHost<ClipFileInfoDto[]>(HostBridgeMethods.ClipItemsFilesList, { id });
  },
  paste(id: string): Promise<void> {
    return callHost<void>(HostBridgeMethods.ClipItemsPaste, { id });
  },
  togglePin(id: string): Promise<void> {
    return callHost<void>(HostBridgeMethods.ClipItemsPinToggle, { id });
  },
  favorite(id: string): Promise<void> {
    return callHost<void>(HostBridgeMethods.ClipItemsFavorite, { id });
  },
  delete(id: string): Promise<void> {
    return callHost<void>(HostBridgeMethods.ClipItemsDelete, { id });
  },
  clearAll(): Promise<ClipDeferredClearState> {
    return callHost<ClipDeferredClearState>(HostBridgeMethods.ClipItemsClearAll);
  },
  clearNonTop(): Promise<ClipDeferredClearState> {
    return callHost<ClipDeferredClearState>(HostBridgeMethods.ClipItemsClearNonTop);
  },
  cancelDeferredClear(clearId: string): Promise<void> {
    return callHost<void>(HostBridgeMethods.ClipItemsClearCancel, { clearId });
  },
  getPendingDeferredClear(): Promise<ClipDeferredClearState | null> {
    return callHost<ClipDeferredClearState | null>(HostBridgeMethods.ClipItemsClearPendingGet);
  },
  /** Clipboard list page — insert text item(s) into history (`POST /clip/items/add-text`). */
  addText(payload: AddClipTextRequest): Promise<CountResultResponse> {
    return callHost<CountResultResponse>(HostBridgeMethods.ClipItemsAddText, payload);
  },
  /** Favorites page — insert text item(s) into history (`favor.addText`). */
  addTextForFavorites(payload: AddClipTextRequest): Promise<CountResultResponse> {
    return callHost<CountResultResponse>(HostBridgeMethods.FavorAddText, payload);
  },
  hideWindow(): Promise<void> {
    return callHost<void>(HostBridgeMethods.ClipWindowHide);
  },
  fifoPreview(payload: {
    endId?: string;
    ids?: string[];
    visibleIds?: string[];
  }): Promise<ClipItemDto[]> {
    return callHost<ClipItemDto[]>(HostBridgeMethods.ClipFifoPreview, payload);
  },
  fifoArm(ids: string[]): Promise<FifoPasteStatusDto> {
    return callHost<FifoPasteStatusDto>(HostBridgeMethods.ClipFifoArm, { ids });
  },
  fifoCancel(): Promise<FifoPasteStatusDto> {
    return callHost<FifoPasteStatusDto>(HostBridgeMethods.ClipFifoCancel);
  },
  fifoStatus(): Promise<FifoPasteStatusDto> {
    return callHost<FifoPasteStatusDto>(HostBridgeMethods.ClipFifoStatus);
  },
  multiPaste(payload: MultiPasteRequest): Promise<void> {
    return callHost<void>(HostBridgeMethods.ClipItemsPasteBatch, payload);
  },
  pastePlainText(ids: string[]): Promise<void> {
    return callHost<void>(HostBridgeMethods.ClipItemsPastePlainText, { ids });
  },
  pasteStandardText(ids: string[]): Promise<void> {
    return callHost<void>(HostBridgeMethods.ClipItemsPasteStandardText, { ids });
  },
  copy(ids: string[]): Promise<void> {
    return callHost<void>(HostBridgeMethods.ClipItemsCopy, { ids });
  },
  getPinOverlayStatus(): Promise<ClipPinOverlayStatusDto> {
    return callHost<ClipPinOverlayStatusDto>(HostBridgeMethods.ClipPinOverlayStatusGet);
  },
  pinOverlay(payload: ClipPinOverlayRequest): Promise<void> {
    return callHost<void>(HostBridgeMethods.ClipItemsPinOverlay, payload);
  },
  copyAsGif(id: string): Promise<void> {
    return callHost<void>(HostBridgeMethods.ClipItemsCopyGif, { id });
  },
  splitLines(id: string): Promise<CountResultResponse> {
    return callHost<CountResultResponse>(HostBridgeMethods.ClipItemsSplitLines, { id });
  },
  splitFiles(id: string): Promise<CountResultResponse> {
    return callHost<CountResultResponse>(HostBridgeMethods.ClipItemsSplitFiles, { id });
  },
  reveal(id: string, target: "file" | "folder"): Promise<void> {
    return callHost<void>(HostBridgeMethods.ClipItemsReveal, { id, target });
  },
  openClipItemPath(id: string, path: string): Promise<void> {
    return callHost<void>(HostBridgeMethods.ClipItemsOpenPath, { id, path });
  },
  /** Shell-open a rooted file or directory path that exists (list inline path links). */
  openShellPath(path: string): Promise<void> {
    return callHost<void>(HostBridgeMethods.ClipShellOpenPath, { path });
  },
  /** Reveal path in Save As/Open dialog when present, otherwise Explorer select/open. */
  revealShellPath(path: string): Promise<void> {
    return callHost<void>(HostBridgeMethods.ClipShellRevealPath, { path });
  },
  /** Shell-open mailto/http(s) via ClipHost (docs and embedded UI). */
  openShellUri(uri: string): Promise<void> {
    return callHost<void>(HostBridgeMethods.ClipShellOpenUri, { uri });
  },
  /** Whether a normalized local path exists (list row marker); does not open shell. */
  pathExistence(path: string): Promise<ClipPathExistenceDto> {
    return callHost<ClipPathExistenceDto>(HostBridgeMethods.ClipPathExistenceGet, { path });
  },
  distinct(payload: DistinctRequest): Promise<CountResultResponse> {
    return callHost<CountResultResponse>(HostBridgeMethods.ClipItemsDistinct, payload);
  },
  async getConfig(options?: { syncAppearance?: boolean }): Promise<ClipConfigDto> {
    const revision = readThemeDomRevision();
    const appearanceRevision = readStoredClipAppearanceRevision();
    const c = await callHost<ClipConfigDto>(HostBridgeMethods.ClipConfigGet);
    // A theme click may land while this read is in flight. Skip the stale paint.
    if (options?.syncAppearance !== false && appearanceRevision === readStoredClipAppearanceRevision() && revision === readThemeDomRevision()) {
      applyStoredClipAppearance(c);
    }
    return c;
  },
  getFilters(): Promise<ClipFilterItemDto[]> {
    return callHost<ClipFilterItemDto[]>(HostBridgeMethods.ClipFiltersGet);
  },
  getFilterView(): Promise<ClipFilterViewDto> {
    return callHost<ClipFilterViewDto>(HostBridgeMethods.ClipFilterViewGet);
  },
  async updateConfig(payload: ClipConfigDto): Promise<void> {
    const revision = readThemeDomRevision();
    const appearanceRevision = readStoredClipAppearanceRevision();
    await callHost<{ ok: boolean }>(HostBridgeMethods.ClipConfigUpdate, payload);
    if (appearanceRevision === readStoredClipAppearanceRevision() && revision === readThemeDomRevision()) {
      applyStoredClipAppearance(payload);
    }
  },
  async getConfigCatalog(): Promise<ConfigCatalogResponse> {
    const catalog = await callHost<ConfigCatalogResponse>(HostBridgeMethods.SettingsCatalogGet);
    return MOBILE_SYNC_UI_VISIBLE ? catalog : {
      ...catalog,
      configs: (catalog.configs ?? []).filter((config) => config.id !== "mobileSync")
    };
  },
  getConfigForm(configId: string): Promise<ConfigFormResponse> {
    return callHost<ConfigFormResponse>(HostBridgeMethods.SettingsFormGet, { configId });
  },
  updateConfigForm(configId: string, payload: ConfigFormUpdateRequest): Promise<ConfigFormResponse> {
    return callHost<ConfigFormResponse>(HostBridgeMethods.SettingsFormUpdate, { configId, ...payload });
  },
  pickFolder(payload?: FolderPickRequest | null): Promise<FolderPickResponse> {
    // One renderer owns one pending folder selection. Never replay a dialog
    // through REST after an uncertain RPC result: the native window may be open.
    if (!pendingFolderPick) {
      pendingFolderPick = callHost<FolderPickResponse>(HostBridgeMethods.ClipUiPickFolder, payload ?? {})
        .finally(() => { pendingFolderPick = null; });
    }
    return pendingFolderPick;
  },
  pickImageFile(payload?: FolderPickRequest | null): Promise<FolderPickResponse> {
    return request<FolderPickResponse>("/clip/ui/pick-image-file", {
      method: "POST",
      body: createUtf8JsonBody(payload ?? {})
    });
  },
  stageWindowBackgroundImage(file: File): Promise<FolderPickResponse> {
    const form = new FormData();
    form.append("file", file, file.name);
    return request<FolderPickResponse>("/clip/ui/stage-window-background-image", {
      method: "POST",
      body: form
    });
  },
  pickFiles(payload?: PathsPickRequest | null): Promise<PathsPickResponse> {
    return callHost<PathsPickResponse>(HostBridgeMethods.ClipUiPickFiles, payload ?? {});
  },
  pickDirectories(payload?: PathsPickRequest | null): Promise<PathsPickResponse> {
    return callHost<PathsPickResponse>(HostBridgeMethods.ClipUiPickDirectories, payload ?? {});
  },
  searchFavorites(payload: FavorListRequest): Promise<FavorListResponse> {
    return callHost<FavorListResponse>(HostBridgeMethods.FavorSearch, payload);
  },
  getFavorItemsByIds(ids: string[]): Promise<FavorItemDto[]> {
    if (ids.length === 0) {
      return Promise.resolve([]);
    }
    return callHost<FavorItemDto[]>(HostBridgeMethods.FavorItemGetByIds, { ids });
  },
  copyFavorite(id: string): Promise<void> {
    return callHost<void>(HostBridgeMethods.FavorItemCopy, { id });
  },
  pasteFavorite(id: string, payload?: FavoritePasteRequest | null): Promise<void> {
    return callHost<void>(HostBridgeMethods.FavorItemPaste, { id, ...(payload ?? {}) });
  },
  getFavoriteTree(): Promise<FavorTreeResponse> {
    return callHost<FavorTreeResponse>(HostBridgeMethods.FavorTreeGet);
  },
  getFavorite(id: string): Promise<FavorItemDetailDto> {
    return callHost<FavorItemDetailDto>(HostBridgeMethods.FavorItemGet, { id });
  },
  getQuickerStepsSummary(stepData: string): Promise<QuickerActionStepsSummaryDto> {
    return callHost<QuickerActionStepsSummaryDto>(HostBridgeMethods.QuickerStepsSummaryGet, { stepData });
  },
  getQuickerStepsPresentation(stepData: string): Promise<QuickerActionStepsPresentationDto> {
    return callHost<QuickerActionStepsPresentationDto>(HostBridgeMethods.QuickerStepsPresentationGet, { stepData });
  },
  getQuickerActionMetadataBatch(actionIds: string[]): Promise<QuickerActionMetadataDto[]> {
    return callHost<QuickerActionMetadataDto[]>(HostBridgeMethods.QuickerActionMetadataBatchGet, { actionIds });
  },
  updateFavorite(id: string, payload: FavorEditRequest): Promise<FavorItemDetailDto> {
    return callHost<FavorItemDetailDto>(HostBridgeMethods.FavorItemUpdate, { id, ...payload });
  },
  deleteFavorite(id: string): Promise<void> {
    return callHost<void>(HostBridgeMethods.FavorItemDelete, { id });
  },
  addFavoritePaths(payload: FavorAddPathsRequest): Promise<CountResultResponse> {
    return callHost<CountResultResponse>(HostBridgeMethods.FavorPathsAdd, payload);
  },
  addFavoriteFolder(payload: FavorAddFolderRequest): Promise<FavorItemDetailDto> {
    return callHost<FavorItemDetailDto>(HostBridgeMethods.FavorFolderCreate, payload);
  },
  addFavoriteTextItems(payload: FavorAddTextItemsRequest): Promise<CountResultResponse> {
    return callHost<CountResultResponse>(HostBridgeMethods.FavorTextItemsAdd, payload);
  },
  addFavoriteLink(payload?: FavorAddLinkRequest | null): Promise<FavorItemDetailDto> {
    return callHost<FavorItemDetailDto>(HostBridgeMethods.FavorLinkAdd, payload ?? {});
  },
  getFavoriteClipboardPasteOptions(): Promise<FavorClipboardPasteOptionsResponse> {
    return callHost<FavorClipboardPasteOptionsResponse>(HostBridgeMethods.FavorClipboardPasteOptionsGet);
  },
  addFavoriteFromClipboard(payload?: FavorAddFromClipboardRequest | null): Promise<CountResultResponse> {
    return callHost<CountResultResponse>(HostBridgeMethods.FavorFromClipboardAdd, payload ?? {});
  },
  getFavorCloudSyncStatus(): Promise<FavorCloudSyncStatusResponse> {
    return callHost<FavorCloudSyncStatusResponse>(HostBridgeMethods.FavorCloudSyncStatusGet);
  },
  getFavorCloudSyncProgress(): Promise<FavorCloudSyncProgressResponse> {
    return callHost<FavorCloudSyncProgressResponse>(HostBridgeMethods.FavorCloudSyncProgressGet);
  },
  getFavorCloudSyncLogs(limit = 200): Promise<FavorCloudSyncLogsResponse> {
    return callHost<FavorCloudSyncLogsResponse>(HostBridgeMethods.FavorCloudSyncLogsGet, { limit });
  },
  syncFavorCloud(): Promise<FavorCloudSyncResultResponse> {
    return callHost<FavorCloudSyncResultResponse>(HostBridgeMethods.FavorCloudSyncRun);
  },
  cleanupFavorCloud(): Promise<FavorCloudCleanupResultResponse> {
    return callHost<FavorCloudCleanupResultResponse>(HostBridgeMethods.FavorCloudSyncCleanup);
  },
  purgeFavorCloud(): Promise<FavorCloudPurgeResultResponse> {
    return callHost<FavorCloudPurgeResultResponse>(HostBridgeMethods.FavorCloudSyncPurge, {
      confirmed: true
    });
  },
  getCloudSyncProbe(): Promise<HealthCloudSyncProbeResponse> {
    return request<HealthCloudSyncProbeResponse>("/health/cloud-sync");
  },
  getCollectDraft(draftId: string): Promise<CollectDraftDetailResponse> {
    return tryBridgeOrHttp(
      HostBridgeMethods.FavorCollectDraftGet,
      { draftId },
      () =>
        request<CollectDraftDetailResponse>(
          `/clip/collect/drafts/${encodeURIComponent(draftId)}`
        )
    );
  },
  commitCollectDraft(draftId: string, payload: CollectDraftCommitRequest): Promise<void> {
    return tryBridgeOrHttp(
      HostBridgeMethods.FavorCollectDraftCommit,
      { draftId, ...payload },
      () =>
        request<void>(`/clip/collect/drafts/${encodeURIComponent(draftId)}/commit`, {
          method: "POST",
          body: createUtf8JsonBody(payload)
        })
    );
  },
  discardCollectDraft(draftId: string): Promise<void> {
    return tryBridgeOrHttp(
      HostBridgeMethods.FavorCollectDraftDiscard,
      { draftId },
      () =>
        request<void>(`/clip/collect/drafts/${encodeURIComponent(draftId)}`, {
          method: "DELETE"
        })
    );
  },
  getPanelCatalog(): Promise<PanelCatalogResponse> {
    return callHost<PanelCatalogResponse>(HostBridgeMethods.PanelCatalogGet);
  },
  getPanelLayout(): Promise<PanelLayoutResponse> {
    return callHost<PanelLayoutResponse>(HostBridgeMethods.PanelLayoutGet);
  },
  getPanelPage(favorId: string, folderId?: string | null): Promise<PanelPageResponse> {
    return callHost<PanelPageResponse>(HostBridgeMethods.PanelPageGet, {
      favorId,
      folderId: folderId ?? undefined
    });
  },
  invokePanelItem(
    itemId: string,
    favorId: string,
    body?: PanelInvokeRequest
  ): Promise<PanelInvokeResponse> {
    return callHost<PanelInvokeResponse>(HostBridgeMethods.PanelItemInvoke, {
      itemId,
      favorId,
      ...(body ?? {})
    });
  },
  reorderPanelChildren(payload: PanelReorderRequest): Promise<void> {
    return callHost<void>(HostBridgeMethods.PanelReorder, payload);
  },
  movePanelChild(payload: PanelMoveRequest): Promise<void> {
    return callHost<void>(HostBridgeMethods.PanelMove, payload);
  },
  showPanelHost(payload?: { favorId?: string; folderId?: string }): Promise<void> {
    return callHost<void>(HostBridgeMethods.PanelShow, payload ?? {});
  },
  showPanelContextMenu(payload: PanelContextMenuRequest): Promise<void> {
    return callHost<void>(HostBridgeMethods.PanelContextMenu, payload);
  },
  getTextActions(): Promise<import("./textActionTypes").TextActionListResponse> {
    return callHost<import("./textActionTypes").TextActionListResponse>(HostBridgeMethods.TextActionListGet);
  },
  upsertTextAction(
    payload: import("./textActionTypes").TextActionUpsertRequest
  ): Promise<import("./textActionTypes").TextActionDto> {
    return callHost<import("./textActionTypes").TextActionDto>(HostBridgeMethods.TextActionItemUpsert, payload);
  },
  deleteTextAction(id: string): Promise<void> {
    return callHost<void>(HostBridgeMethods.TextActionItemDelete, { id });
  }
};
