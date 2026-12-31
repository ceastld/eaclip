import type { ClipRealtimeConnection } from "../core/clipRealtimeClient";
import type { CSSProperties, KeyboardEvent as ReactKeyboardEvent, MouseEvent as ReactMouseEvent } from "react";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useCategoryTabsOverflowCompact } from "./useCategoryTabsOverflowCompact";
import { useNavigate, useLocation, useSearchParams } from "react-router-dom";
import { postClipboardHostChrome } from "../core/clipboardHostChrome";
import { isClipHostFavoritesRoute } from "../core/clipHostPrimaryTabs";
import { acquireSharedClipWebSession, clipApi, releaseSharedClipWebSession } from "../core/apiClient";
import { getExecutionSourceHandle } from "../core/clipHostExecutionContext";
import { getClipListItemHoverPrimaryAction } from "../core/clipListExecuteModeOptions";
import { useClipListSettings } from "../core/useClipListSettings";
import { createClipRealtimeConnection } from "../core/clipRealtimeClient";
import type { CollectDraftDetailResponse, FavorItemDto } from "../core/apiClient";
import {
  readFavoritesListCache,
  writeFavoritesListCache,
  type FavoritesListCacheSnapshot
} from "../core/clipPrimaryTabListCache";
import {
  materializeFavorListFromResponse,
  removeFavorSourceIds,
  upsertFavorSourceItems
} from "../core/clipSourceCache";
import type { FavoritesChangedEventPayload } from "../core/clipRealtimeClient";
import { openSuperPanelHost } from "../core/openSuperPanelHost";
import { FilterBox } from "./FilterBox";
import {
  ClipContextMenuOverlay,
  openClipContextMenuAt,
  useClipContextMenuDismiss,
  type ClipContextMenuState
} from "./clipContextMenu";
import { buildFavoriteContextMenuEntries } from "./favoritesContextMenu";
import type { FaIconGlyph } from "./clipListItemFaIcons";
import {
  ClipListItemFaIcon,
  faLightClipboard,
  faLightFile,
  faLightFolder,
  faLightImage,
  faLightLink,
  faLightPlus,
  faLightText,
  faLightThLarge
} from "./clipListItemFaIcons";
import {
  displayFavoriteTitle,
  favoriteCategoryOptions,
  mapKindToCategory,
  type FavoriteCategory
} from "./favoritesItemUtils";
import { FavoriteListItemRow } from "./FavoriteListItemRow";
import { isComposingKeyboardEvent, isEditableTextKeyboardTarget } from "../core/editableDom";
import { useFavoriteDeleteConfirm } from "./useFavoriteDeleteConfirm";
import { withUnknownFavorOperation } from "../core/pendingFavorOperation";
import { FavoriteItemEditorDrawer } from "./FavoriteItemEditorDrawer";
import { ClipBottomToolbar } from "./ClipBottomToolbar";
import { FavoritesAddMenu } from "./FavoritesAddMenu";
import { FavorFolderPickerPopup } from "./FavorFolderPickerPopup";
import { folderChoicesToPickerRows } from "../core/favorFolderPickerUtils";

const pageSize = 100;
const disconnectedPollMs = 800;
const hiddenPollMs = 2000;
/** Connected but empty folder: favoritesChanged push covers new items, so stop re-querying. */
const emptyListMaxPolls = 8;
const hostToolbarFocusSearchParam = "focusSearch";
const webViewResumeEventName = "clip-host-webview-resume";
/** A refresh stuck this long is treated as lost so later pushes are not dropped. */
const staleRefreshTakeoverMs = 8000;

function isFavoriteToolbarSearchInput(el: Element | null | undefined): boolean {
  return el != null && el.classList.contains("filterbox-input");
}

/** Do not map Enter to paste while typing or inside favorites modal overlays. */
function shouldDeferFavoriteEnterPaste(event: ReactKeyboardEvent<Element>): boolean {
  const t = event.target instanceof Element ? event.target : null;
  const active = document.activeElement instanceof Element ? document.activeElement : null;
  if (isFavoriteToolbarSearchInput(t) || isFavoriteToolbarSearchInput(active)) {
    return false;
  }
  if (isEditableTextKeyboardTarget(event.target)) {
    return true;
  }
  if (isEditableTextKeyboardTarget(document.activeElement)) {
    return true;
  }
  const modalSelector = ".favorites-rename-overlay, .clip-item-editor-overlay";
  if (t?.closest(modalSelector)) {
    return true;
  }
  return active?.closest(modalSelector) != null;
}

function isSearchActivatorKey(event: ReactKeyboardEvent<Element>): boolean {
  if (event.ctrlKey || event.metaKey || event.altKey) {
    return false;
  }
  if (event.key === "Process") {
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

function hasArrowNavigationShortcutBlockingModifiers(
  event: Pick<ReactKeyboardEvent, "ctrlKey" | "metaKey" | "altKey">
): boolean {
  return event.ctrlKey || event.metaKey || event.altKey;
}

function favoriteCategoryGlyph(key: FavoriteCategory): FaIconGlyph {
  switch (key) {
    case "all":
      return faLightThLarge;
    case "text":
      return faLightText;
    case "image":
      return faLightImage;
    case "file":
      return faLightFile;
    case "link":
      return faLightLink;
    case "folder":
      return faLightFolder;
    case "other":
      return faLightClipboard;
    default:
      return faLightThLarge;
  }
}

function readWarmFavoritesListCache(): FavoritesListCacheSnapshot | null {
  const cached = readFavoritesListCache();
  return cached != null && Array.isArray(cached.items) ? cached : null;
}

/**
 * Fingerprint for favor list rows. loadFirstPage skips setItems when unchanged so
 * silent refresh / remount reload does not remount rows (images, etc.).
 */
function favorItemDtoListFingerprint(x: FavorItemDto): string {
  return JSON.stringify({
    id: x.id,
    parentId: x.parentId,
    title: x.title,
    summary: x.summary,
    kind: x.kind,
    isFolder: x.isFolder,
    childrenCount: x.childrenCount,
    createTime: x.createTime,
    updateTime: x.updateTime,
    sourceProcessName: x.sourceProcessName,
    fileCount: x.fileCount,
    filePaths: x.filePaths,
    textLength: x.textLength ?? null,
    imRichOrigin: x.imRichOrigin ?? null,
    imRichSegments: x.imRichSegments,
    actionIcon: x.actionIcon ?? null
  });
}

export function FavoritesPage(): JSX.Element {
  const warmFavoritesCacheRef = useRef(readWarmFavoritesListCache());
  const warmFavoritesCache = warmFavoritesCacheRef.current;
  if (warmFavoritesCache?.items.length) {
    upsertFavorSourceItems(warmFavoritesCache.items);
  }
  const [searchParams, setSearchParams] = useSearchParams();
  const navigate = useNavigate();
  const { pathname } = useLocation();
  const isFavoritesRoute = isClipHostFavoritesRoute(pathname);
  const draftIdParam = searchParams.get("draftId");

  const [query, setQuery] = useState(() => warmFavoritesCache?.query ?? "");
  const [category, setCategory] = useState<FavoriteCategory>(
    () => (warmFavoritesCache?.category as FavoriteCategory | undefined) ?? "all"
  );
  const { categoryTabsRef, isCategoryTabIconOnly } = useCategoryTabsOverflowCompact();
  const [sortBy, setSortBy] = useState<"updated" | "title">(
    () => warmFavoritesCache?.sortBy ?? "updated"
  );
  const [items, setItems] = useState<FavorItemDto[]>(() => warmFavoritesCache?.items ?? []);
  const [total, setTotal] = useState(() => warmFavoritesCache?.total ?? 0);
  const [hasMore, setHasMore] = useState(() => warmFavoritesCache?.hasMore ?? false);
  const [loading, setLoading] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [error, setError] = useState("");
  const [hasLoadedOnce, setHasLoadedOnce] = useState(() => warmFavoritesCache != null);
  const hasLoadedOnceRef = useRef(warmFavoritesCache != null);
  const itemsLengthRef = useRef(warmFavoritesCache?.items.length ?? 0);
  const itemsSignatureRef = useRef(
    (warmFavoritesCache?.items ?? []).map(favorItemDtoListFingerprint).join("\n")
  );
  const { confirmFolderDelete, deleteConfirmDialog } = useFavoriteDeleteConfirm();
  const deleteInFlightRef = useRef(false);
  const [favoriteEditorTarget, setFavoriteEditorTarget] = useState<FavorItemDto | null>(null);

  const [collectBundle, setCollectBundle] = useState<CollectDraftDetailResponse | null>(null);
  const [collectTitle, setCollectTitle] = useState("");
  const [collectContent, setCollectContent] = useState("");
  const [collectParentId, setCollectParentId] = useState("");
  const [collectLoading, setCollectLoading] = useState(false);
  const [collectError, setCollectError] = useState("");
  const [collectSubmitting, setCollectSubmitting] = useState(false);
  const [addFavoriteLoading, setAddFavoriteLoading] = useState(false);
  const [addFavoriteDialogOpen, setAddFavoriteDialogOpen] = useState(false);
  const [addFavoriteBatchDialogOpen, setAddFavoriteBatchDialogOpen] = useState(false);
  const [addFavoriteDraftText, setAddFavoriteDraftText] = useState("");
  const [addFavoriteBatchDraftText, setAddFavoriteBatchDraftText] = useState("");
  const [addFavoriteDialogError, setAddFavoriteDialogError] = useState("");
  const [favoritesSortPopupOpen, setFavoritesSortPopupOpen] = useState(false);
  const [favoritesAddMenuOpen, setFavoritesAddMenuOpen] = useState(false);
  const [sessionReady, setSessionReady] = useState(false);
  const [wsConnected, setWsConnected] = useState(false);
  const [realtimeEpoch, setRealtimeEpoch] = useState(0);
  const listSettings = useClipListSettings({ onError: setError, isActiveRoute: isFavoritesRoute });
  const [favoriteActiveIndex, setFavoriteActiveIndexState] = useState<number>(-1);
  const favoriteActiveIndexForHostRef = useRef(favoriteActiveIndex);
  function setFavoriteActiveIndex(value: number | ((prev: number) => number)): void {
    const next = typeof value === "function" ? value(favoriteActiveIndexForHostRef.current) : value;
    favoriteActiveIndexForHostRef.current = next;
    setFavoriteActiveIndexState(next);
  }
  const [contextMenu, setContextMenu] = useState<ClipContextMenuState | null>(null);

  const latestQueryRef = useRef(query);
  /** Skip the first non-silent fetch after remount when cache already painted the list. */
  const skipVisibleReloadFromCacheRef = useRef(warmFavoritesCache != null);

  useEffect(() => {
    hasLoadedOnceRef.current = hasLoadedOnce;
  }, [hasLoadedOnce]);

  const refreshInFlightRef = useRef(false);
  const refreshStartedAtRef = useRef(0);
  const refreshPendingRef = useRef(false);
  /** Skips the reload on the mount pass, where loadFirstPage already runs. */
  const reactivateReloadArmedRef = useRef(false);
  const triggerRealtimeRefreshRef = useRef<(payload?: FavoritesChangedEventPayload) => Promise<void>>(
    async () => Promise.resolve()
  );
  const favoritesToolbarSearchRef = useRef<HTMLInputElement | null>(null);
  const favoritesSortPopupRef = useRef<HTMLDivElement | null>(null);
  const favoritesAddMenuRef = useRef<HTMLDivElement | null>(null);
  const favoritesListboxRef = useRef<HTMLUListElement | null>(null);
  const contextMenuRef = useRef<HTMLDivElement | null>(null);
  const skipFavoriteKeyboardNavRef = useRef(false);
  const dismissFavoriteEscapeLayersRef = useRef<() => boolean>(() => false);
  const dispatchFavoriteNavigationKeyForHostRef = useRef<(key: string) => void>(() => {});

  latestQueryRef.current = query;

  useEffect(() => {
    if (!hasLoadedOnce) {
      return;
    }
    const cached = readFavoritesListCache();
    if (cached == null) {
      return;
    }
    if (
      cached.query === query &&
      cached.category === category &&
      cached.sortBy === sortBy
    ) {
      return;
    }
    writeFavoritesListCache({
      ...cached,
      query,
      category,
      sortBy
    });
  }, [query, category, sortBy, hasLoadedOnce]);

  useClipContextMenuDismiss(contextMenu, () => setContextMenu(null), contextMenuRef);

  const visibleItems = useMemo(() => {
    const source = category === "all"
      ? items
      : items.filter((x) => mapKindToCategory(x) === category);
    if (sortBy === "title") {
      return [...source].sort((a, b) =>
        displayFavoriteTitle(a).localeCompare(displayFavoriteTitle(b))
      );
    }
    return source;
  }, [items, category, sortBy]);

  const collectFolderRows = useMemo(
    () => folderChoicesToPickerRows(collectBundle?.folderChoices ?? []),
    [collectBundle?.folderChoices]
  );

  skipFavoriteKeyboardNavRef.current =
    favoriteEditorTarget != null ||
    collectBundle != null ||
    addFavoriteDialogOpen ||
    addFavoriteBatchDialogOpen ||
    favoritesSortPopupOpen ||
    favoritesAddMenuOpen ||
    listSettings.bottomToolbarSettingsOpen ||
    contextMenu != null ||
    deleteConfirmDialog != null ||
    (draftIdParam != null && draftIdParam.length > 0);

  useEffect(() => {
    setFavoriteActiveIndex((prev) => {
      const n = visibleItems.length;
      if (n === 0) {
        return -1;
      }
      if (prev >= n) {
        return n - 1;
      }
      return prev;
    });
  }, [visibleItems]);

  const favoriteHoverPrimaryAction = useMemo(
    () => getClipListItemHoverPrimaryAction(listSettings.clipListExecuteMode),
    [listSettings.clipListExecuteMode]
  );

  useLayoutEffect(() => {
    if (favoriteActiveIndex < 0) {
      return;
    }
    const root = favoritesListboxRef.current;
    const row = root?.querySelector(`[data-fav-row-index="${favoriteActiveIndex}"]`);
    if (row instanceof HTMLElement) {
      row.scrollIntoView({ block: "nearest", inline: "nearest" });
    }
  }, [favoriteActiveIndex, visibleItems]);

  async function loadFirstPage(options?: {
    silent?: boolean;
    preferTake?: number;
    projection?: "full" | "idsMatch";
    skipSignatureCheck?: boolean;
  }): Promise<void> {
    // After first paint, keep the previous list visible (ClipboardPage pattern).
    const silent = options?.silent === true || hasLoadedOnceRef.current;
    if (!silent) {
      setLoading(true);
      setError("");
    }
    try {
      const take =
        options?.preferTake != null
          ? Math.min(500, Math.max(pageSize, options.preferTake))
          : pageSize;
      const projection =
        options?.projection ?? (hasLoadedOnceRef.current ? "idsMatch" : "full");
      const page = await clipApi.searchFavorites({
        query: latestQueryRef.current,
        skip: 0,
        take,
        includeFolders: true,
        projection
      });
      const nextItems = await materializeFavorListFromResponse(page, (ids) =>
        clipApi.getFavorItemsByIds(ids)
      );
      const nextTotal = page.total ?? 0;
      const nextHasMore = page.hasMore ?? nextItems.length < nextTotal;
      const nextSignature = nextItems.map(favorItemDtoListFingerprint).join("\n");
      if (options?.skipSignatureCheck || itemsSignatureRef.current !== nextSignature) {
        itemsSignatureRef.current = nextSignature;
        itemsLengthRef.current = nextItems.length;
        setItems(nextItems);
      }
      setTotal((prev) => (prev === nextTotal ? prev : nextTotal));
      setHasMore((prev) => (prev === nextHasMore ? prev : nextHasMore));
      setHasLoadedOnce(true);
      writeFavoritesListCache({
        items: nextItems,
        total: nextTotal,
        hasMore: nextHasMore,
        query: latestQueryRef.current,
        category,
        sortBy
      });
      if (silent) {
        setError("");
      }
    } catch (err) {
      setError((err as Error).message);
      setHasLoadedOnce(true);
    } finally {
      if (!silent) {
        setLoading(false);
      }
    }
  }

  async function triggerRealtimeRefresh(payload?: FavoritesChangedEventPayload): Promise<void> {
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
      if (payload?.op === "delta") {
        if (payload.ids?.length) {
          removeFavorSourceIds(payload.ids);
        }
        if (payload.upsertIds?.length) {
          const fetched = await clipApi.getFavorItemsByIds(payload.upsertIds);
          upsertFavorSourceItems(fetched);
        }
      }
      await loadFirstPage({
        silent: true,
        preferTake: Math.max(pageSize, itemsLengthRef.current),
        projection: "idsMatch",
        skipSignatureCheck: true
      });
    } finally {
      refreshInFlightRef.current = false;
      if (refreshPendingRef.current) {
        refreshPendingRef.current = false;
        void triggerRealtimeRefresh();
      }
    }
  }

  triggerRealtimeRefreshRef.current = triggerRealtimeRefresh;

  async function loadMore(): Promise<void> {
    if (loadingMore || !hasMore) {
      return;
    }
    setLoadingMore(true);
    setError("");
    try {
      const projection = hasLoadedOnceRef.current ? "idsMatch" : "full";
      const page = await clipApi.searchFavorites({
        query: latestQueryRef.current,
        skip: items.length,
        take: pageSize,
        includeFolders: true,
        projection
      });
      const nextItems = await materializeFavorListFromResponse(page, (ids) =>
        clipApi.getFavorItemsByIds(ids)
      );
      const merged = [...items, ...nextItems];
      const nextTotal = page.total ?? total;
      const nextHasMore = page.hasMore ?? merged.length < nextTotal;
      itemsSignatureRef.current = merged.map(favorItemDtoListFingerprint).join("\n");
      itemsLengthRef.current = merged.length;
      setItems(merged);
      setTotal(nextTotal);
      setHasMore(nextHasMore);
      writeFavoritesListCache({
        items: merged,
        total: nextTotal,
        hasMore: nextHasMore,
        query: latestQueryRef.current,
        category,
        sortBy
      });
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setLoadingMore(false);
    }
  }

  useEffect(() => {
    let hub: ClipRealtimeConnection | null = null;
    let holdingSession = false;
    let cancelled = false;
    let retryTimer: number | null = null;

    const applyRealtimeStatus = (isConnected: boolean): void => {
      if (cancelled) {
        return;
      }
      setWsConnected(isConnected);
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

        const onFavoritesPush = (payload?: FavoritesChangedEventPayload): void => {
          void triggerRealtimeRefreshRef.current(payload);
        };

        hub = createClipRealtimeConnection(sessionId, {
          onFavoritesChanged: onFavoritesPush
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

          applyRealtimeStatus(false);
          setSessionReady(true);
        }
      } catch (err) {
        if (!cancelled) {
          setError((err as Error).message);
          setWsConnected(false);
          retryTimer = window.setTimeout(() => {
            setRealtimeEpoch((n) => n + 1);
          }, 800);
        }
      }
    })();

    return () => {
      cancelled = true;
      if (retryTimer !== null) {
        window.clearTimeout(retryTimer);
      }
      if (hub !== null) {
        void hub.stop();
      }
      refreshInFlightRef.current = false;
      refreshPendingRef.current = false;
      setSessionReady(false);
      setWsConnected(false);
      if (holdingSession) {
        releaseSharedClipWebSession();
        holdingSession = false;
      }
    };
  }, [realtimeEpoch]);

  useEffect(() => {
    if (!sessionReady) {
      return;
    }
    let cancelled = false;
    void (async () => {
      try {
        const applyInitialConfig = listSettings.beginConfigRead();
        const c = await clipApi.getConfig();
        if (!cancelled) {
          applyInitialConfig(c);
        }
      } catch {
        // Keep default execute mode when config is unavailable.
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [sessionReady]);

  useEffect(() => {
    if (!isFavoritesRoute) {
      return;
    }
    if (searchParams.get(hostToolbarFocusSearchParam) !== "1") {
      return;
    }
    const rest = new URLSearchParams(searchParams);
    rest.delete(hostToolbarFocusSearchParam);
    setSearchParams(rest, { replace: true });
    const qs = rest.toString();
    const routeForChrome = qs ? `/favorites?${qs}` : "/favorites";
    postClipboardHostChrome(routeForChrome, false, true);
    requestAnimationFrame(() => {
      requestAnimationFrame(() => {
        const el = favoritesToolbarSearchRef.current;
        if (!el) {
          return;
        }
        el.focus();
        const end = el.value.length;
        el.setSelectionRange(end, end);
      });
    });
  }, [searchParams, setSearchParams, isFavoritesRoute]);

  useEffect(() => {
    if (!sessionReady) {
      return;
    }
    if (skipVisibleReloadFromCacheRef.current) {
      skipVisibleReloadFromCacheRef.current = false;
      void loadFirstPage({ silent: true });
      return;
    }
    void loadFirstPage();
  }, [query, sessionReady]);

  /**
   * KeepAlive keeps this page mounted for the whole session, so a single missed
   * favoritesChanged push would leave the list stale until the app restarts.
   * Reload whenever the 收藏 tab regains focus, the host window is shown again,
   * or the WebView recovers from sleep (cea-action-issues#38).
   */
  useEffect(() => {
    if (!sessionReady || !isFavoritesRoute) {
      return;
    }

    // Full projection refreshes stale cached rows; the signature check still
    // suppresses setItems when nothing actually changed.
    const reload = (): void => {
      void loadFirstPage({
        silent: true,
        preferTake: Math.max(pageSize, itemsLengthRef.current),
        projection: "full"
      });
    };

    if (reactivateReloadArmedRef.current) {
      reload();
    } else {
      reactivateReloadArmedRef.current = true;
    }

    const onVisibilityChange = (): void => {
      if (document.visibilityState === "visible") {
        reload();
      }
    };
    document.addEventListener("visibilitychange", onVisibilityChange);
    window.addEventListener(webViewResumeEventName, reload);
    return () => {
      document.removeEventListener("visibilitychange", onVisibilityChange);
      window.removeEventListener(webViewResumeEventName, reload);
    };
  }, [sessionReady, isFavoritesRoute]);

  useEffect(() => {
    const listNeedsRetry = !hasLoadedOnce || items.length === 0 || !!error;
    if (wsConnected && !listNeedsRetry) {
      return;
    }

    const emptyViewOnly = wsConnected && hasLoadedOnce && !error;
    let emptyViewPollsLeft = emptyListMaxPolls;
    const pollInterval = document.visibilityState === "visible" ? disconnectedPollMs : hiddenPollMs;
    const timer = window.setInterval(() => {
      if (emptyViewOnly && --emptyViewPollsLeft < 0) {
        window.clearInterval(timer);
        return;
      }
      void loadFirstPage({ silent: true });
    }, pollInterval);

    return () => window.clearInterval(timer);
  }, [wsConnected, hasLoadedOnce, error, items.length]);

  useEffect(() => {
    if (!draftIdParam) {
      setCollectBundle(null);
      setCollectTitle("");
      setCollectContent("");
      setCollectParentId("");
      setCollectError("");
      setCollectLoading(false);
      return;
    }

    let cancelled = false;
    void (async () => {
      setCollectLoading(true);
      setCollectError("");
      try {
        const bundle = await clipApi.getCollectDraft(draftIdParam);
        if (cancelled) {
          return;
        }

        setCollectBundle(bundle);
        const d = bundle.detail;
        setCollectTitle(d.title || "");
        setCollectContent(d.summary || "");
        const choices = bundle.folderChoices ?? [];
        setCollectParentId(choices.find((c) => c.id === d.parentId)?.id ?? "");
      } catch (err) {
        if (!cancelled) {
          setCollectError((err as Error).message);
        }
      } finally {
        if (!cancelled) {
          setCollectLoading(false);
        }
      }
    })();

    return () => {
      cancelled = true;
    };
  }, [draftIdParam]);

  useEffect(() => {
    if (!favoritesSortPopupOpen) {
      return;
    }
    const onPointerDown = (event: globalThis.MouseEvent): void => {
      const target = event.target instanceof Node ? event.target : null;
      if (favoritesSortPopupRef.current && target && !favoritesSortPopupRef.current.contains(target)) {
        setFavoritesSortPopupOpen(false);
      }
    };
    window.addEventListener("mousedown", onPointerDown);
    return () => window.removeEventListener("mousedown", onPointerDown);
  }, [favoritesSortPopupOpen]);

  useEffect(() => {
    if (!favoritesAddMenuOpen) {
      return;
    }
    const onPointerDown = (event: globalThis.MouseEvent): void => {
      const target = event.target instanceof Node ? event.target : null;
      if (favoritesAddMenuRef.current && target && !favoritesAddMenuRef.current.contains(target)) {
        setFavoritesAddMenuOpen(false);
      }
    };
    window.addEventListener("mousedown", onPointerDown);
    return () => window.removeEventListener("mousedown", onPointerDown);
  }, [favoritesAddMenuOpen]);

  function dismissFavoriteEscapeLayers(options?: { fromHost?: boolean }): boolean {
    if (contextMenu != null) {
      setContextMenu(null);
      return true;
    }
    if (draftIdParam) {
      closeCollectDraftPopup();
      return true;
    }
    if (favoritesAddMenuOpen) {
      setFavoritesAddMenuOpen(false);
      return true;
    }
    if (listSettings.bottomToolbarSettingsOpen) {
      listSettings.setBottomToolbarSettingsOpen(false);
      return true;
    }
    if (favoritesSortPopupOpen) {
      setFavoritesSortPopupOpen(false);
      return true;
    }
    if (addFavoriteDialogOpen) {
      closeAddFavoriteDialog();
      return true;
    }
    if (addFavoriteBatchDialogOpen) {
      closeAddFavoriteBatchDialog();
      return true;
    }
    if (favoriteEditorTarget != null) {
      if (options?.fromHost) {
        window.dispatchEvent(
          new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })
        );
      } else {
        closeFavoriteEditor();
      }
      return true;
    }
    return false;
  }

  dismissFavoriteEscapeLayersRef.current = () => dismissFavoriteEscapeLayers({ fromHost: true });

  useEffect(() => {
    if (!isFavoritesRoute) {
      return;
    }
    if (
      contextMenu == null &&
      !favoriteEditorTarget &&
      !draftIdParam &&
      !addFavoriteDialogOpen &&
      !addFavoriteBatchDialogOpen &&
      !favoritesSortPopupOpen &&
      !favoritesAddMenuOpen &&
      !listSettings.bottomToolbarSettingsOpen
    ) {
      return;
    }

    const onEscape = (event: globalThis.KeyboardEvent): void => {
      if (isComposingKeyboardEvent(event)) return;
      if (event.key === "Escape" && dismissFavoriteEscapeLayers()) {
        event.preventDefault();
      }
    };
    window.addEventListener("keydown", onEscape);
    return () => {
      window.removeEventListener("keydown", onEscape);
    };
  }, [
    isFavoritesRoute,
    contextMenu,
    favoriteEditorTarget,
    draftIdParam,
    addFavoriteDialogOpen,
    addFavoriteBatchDialogOpen,
    favoritesSortPopupOpen,
    favoritesAddMenuOpen,
    listSettings.bottomToolbarSettingsOpen
  ]);

  const escapeLayerOpenRef = useRef(false);
  escapeLayerOpenRef.current = skipFavoriteKeyboardNavRef.current || deleteConfirmDialog != null;

  /** Host input updates the list without moving focus; Ctrl+F explicitly focuses search. */
  useEffect(() => {
    if (!isFavoritesRoute) {
      return;
    }
    type ClipHostFakeFocusSearchApi = {
      handleEscape: () => boolean;
      hasEscapeLayer: () => boolean;
      appendSearchChar: (ch: string) => void;
      backspaceSearch: () => void;
      routeDigitKey: (digit0To9: number) => void;
      focusSearch: () => void;
      focusSearchIme: () => void;
      dispatchNavigationKey: (key: string) => void;
    };

    const isCurrentList = (): boolean =>
      w.__clipHostFakeFocusSearch === api && !escapeLayerOpenRef.current;
    const appendSearchChar = (ch: string): void => {
      if (!isCurrentList() || !ch || ch.length !== 1) {
        return;
      }
      setQuery((prev) => prev + ch);
    };
    const focusSearchInputAtEnd = (): void => {
      if (!isCurrentList()) {
        return;
      }
      postClipboardHostChrome(pathname, false, true);
      requestAnimationFrame(() => {
        requestAnimationFrame(() => {
          if (!isCurrentList()) {
            return;
          }
          const input = favoritesToolbarSearchRef.current;
          if (!input) {
            return;
          }
          input.focus();
          const end = input.value.length;
          input.setSelectionRange(end, end);
        });
      });
    };
    const api: ClipHostFakeFocusSearchApi = {
      handleEscape: (): boolean => dismissFavoriteEscapeLayersRef.current(),
      hasEscapeLayer: (): boolean => escapeLayerOpenRef.current,
      appendSearchChar,
      backspaceSearch: () => {
        if (isCurrentList()) {
          setQuery((prev) => prev.slice(0, -1));
        }
      },
      routeDigitKey: (digit0To9) => {
        if (Number.isInteger(digit0To9) && digit0To9 >= 0 && digit0To9 <= 9) {
          appendSearchChar(String(digit0To9));
        }
      },
      focusSearch: focusSearchInputAtEnd,
      focusSearchIme: focusSearchInputAtEnd,
      dispatchNavigationKey: (key) => {
        if (isCurrentList()) {
          dispatchFavoriteNavigationKeyForHostRef.current(key);
        }
      }
    };
    const w = window as Window & { __clipHostFakeFocusSearch?: ClipHostFakeFocusSearchApi };
    w.__clipHostFakeFocusSearch = api;
    return () => {
      if (w.__clipHostFakeFocusSearch === api) {
        delete w.__clipHostFakeFocusSearch;
      }
    };
  }, [isFavoritesRoute, pathname]);

  function closeCollectDraftPopup(): void {
    const id = draftIdParam;
    if (id) {
      void clipApi.discardCollectDraft(id).catch(() => {
        // Ignore discard failures (draft may already be committed or expired).
      });
    }
    navigate("/favorites", { replace: true });
    setCollectBundle(null);
    setCollectTitle("");
    setCollectContent("");
    setCollectParentId("");
    setCollectError("");
  }

  async function submitCollectDraft(): Promise<void> {
    if (!draftIdParam) {
      return;
    }

    try {
      setCollectSubmitting(true);
      setCollectError("");
      await clipApi.commitCollectDraft(draftIdParam, {
        parentId: collectParentId,
        title: collectTitle.trim(),
        content: collectContent,
        insertIndex: 0
      });
      navigate("/favorites", { replace: true });
      setCollectBundle(null);
      await loadFirstPage();
    } catch (err) {
      setCollectError((err as Error).message);
    } finally {
      setCollectSubmitting(false);
    }
  }

  async function handleDelete(item: FavorItemDto): Promise<void> {
    if (deleteInFlightRef.current) return;
    deleteInFlightRef.current = true;
    try {
      setError("");
      const deleted = await withUnknownFavorOperation(async (owner) => {
        const confirmed = await confirmFolderDelete(item);
        if (!confirmed) return false;
        await owner.write(() => clipApi.deleteFavorite(item.id));
        return true;
      });
      if (deleted) await loadFirstPage();
    } catch (err) {
      setError((err as Error).message);
    } finally {
      deleteInFlightRef.current = false;
    }
  }

  function openFavoriteEditor(item: FavorItemDto): void {
    setFavoriteEditorTarget(item);
  }

  function closeFavoriteEditor(): void {
    setFavoriteEditorTarget(null);
  }

  /** Host writes to the system clipboard (same idea as ClipboardPage `clipApi.copy`, favorites use `copyFavorite`). */
  async function handleCopy(item: FavorItemDto): Promise<void> {
    if (item.isFolder) {
      return;
    }
    try {
      setError("");
      await clipApi.copyFavorite(item.id);
    } catch (err) {
      setError((err as Error).message);
    }
  }

  /** Paste favorite payload to the foreground target (same semantics as history list paste; honors `clipListExecuteMode` on card click). */
  async function handlePasteFavorite(item: FavorItemDto): Promise<void> {
    if (item.isFolder) {
      return;
    }
    try {
      setError("");
      await clipApi.pasteFavorite(item.id, { sourceHandle: getExecutionSourceHandle() });
    } catch (err) {
      setError((err as Error).message);
    }
  }

  async function openFavoriteShellPath(path: string): Promise<void> {
    try {
      setError("");
      await clipApi.openShellPath(path);
    } catch (err) {
      setError((err as Error).message);
    }
  }

  async function revealFavoriteShellPath(path: string): Promise<void> {
    try {
      setError("");
      await clipApi.revealShellPath(path);
    } catch (err) {
      setError((err as Error).message);
    }
  }

  async function handleOpenInSuperPanel(item?: FavorItemDto): Promise<void> {
    try {
      setError("");
      await openSuperPanelHost(item?.id ? { favorId: item.id } : undefined);
    } catch (err) {
      setError((err as Error).message);
    }
  }

  function openFavoriteItemContextMenu(
    item: FavorItemDto,
    cardIndex: number,
    event: ReactMouseEvent<HTMLElement>
  ): void {
    event.preventDefault();
    event.stopPropagation();
    if (cardIndex >= 0) {
      setFavoriteActiveIndex(cardIndex);
    }
    const entries = buildFavoriteContextMenuEntries(item, {
      close: () => setContextMenu(null),
      onPaste: (target) => void handlePasteFavorite(target),
      onCopy: (target) => void handleCopy(target),
      onEdit: openFavoriteEditor,
      onDelete: (target) => void handleDelete(target),
      onOpenShellPath: (path) => void openFavoriteShellPath(path),
      onRevealShellPath: (path) => void revealFavoriteShellPath(path),
      onOpenInPanel: (target) => void handleOpenInSuperPanel(target)
    });
    setContextMenu(openClipContextMenuAt(event, entries));
  }

  function onFavoritesListShellContextMenu(event: ReactMouseEvent<HTMLElement>): void {
    const target = event.target as HTMLElement | null;
    if (target?.closest(".item")) {
      return;
    }
    setContextMenu(
      openClipContextMenuAt(event, [
        {
          kind: "action",
          key: "scroll-top",
          label: "回到列表顶部",
          onClick: () => {
            setContextMenu(null);
            favoritesListboxRef.current?.scrollTo({ top: 0, behavior: "smooth" });
          }
        },
        {
          kind: "action",
          key: "open-panel",
          label: "打开超级面板",
          onClick: () => {
            setContextMenu(null);
            void handleOpenInSuperPanel();
          }
        }
      ])
    );
  }

  function onFavoriteRowClick(item: FavorItemDto, index: number, event: ReactMouseEvent<HTMLLIElement>): void {
    const target = event.target as HTMLElement | null;
    if (target?.closest(".clip-item-actions")) {
      return;
    }
    setFavoriteActiveIndex(index);
    if (item.isFolder) {
      void handleOpenInSuperPanel(item);
      return;
    }
    if (listSettings.clipListExecuteMode === 1 || listSettings.clipListExecuteMode === 2) {
      void handlePasteFavorite(item);
    }
  }

  function onFavoriteRowDoubleClick(
    item: FavorItemDto,
    index: number,
    event: ReactMouseEvent<HTMLLIElement>
  ): void {
    const target = event.target as HTMLElement | null;
    if (target?.closest(".clip-item-actions")) {
      return;
    }
    setFavoriteActiveIndex(index);
    if (item.isFolder) {
      void handleOpenInSuperPanel(item);
      return;
    }
    if (listSettings.clipListExecuteMode === 2 || listSettings.clipListExecuteMode === 3) {
      event.preventDefault();
      void handlePasteFavorite(item);
    }
  }

  function handleFavoritePrimaryAction(itemId: string): void {
    const item = visibleItems.find((x) => x.id === itemId);
    if (!item || item.isFolder) {
      return;
    }
    if (favoriteHoverPrimaryAction.kind === "copy") {
      void handleCopy(item);
    } else {
      void handlePasteFavorite(item);
    }
  }

  function cycleFavoriteCategory(delta: number): void {
    const keys = favoriteCategoryOptions.map((o) => o.key);
    if (keys.length === 0) return;
    setCategory((current) => {
      const idx = keys.indexOf(current);
      const safe = idx >= 0 ? idx : 0;
      return keys[(safe + delta + keys.length) % keys.length];
    });
  }

  function moveFavoriteListVertical(dir: 1 | -1): void {
    const n = visibleItems.length;
    if (n === 0) {
      return;
    }
    setFavoriteActiveIndex((prev) => {
      if (prev < 0) {
        if (dir > 0) {
          return Math.min(1, n - 1);
        }
        return 0;
      }
      const next = prev + dir;
      if (next >= 0 && next < n) {
        return next;
      }
      return prev;
    });
  }

  function handleFavoriteKeyboardPaste(): void {
    if (visibleItems.length === 0) {
      return;
    }
    const idx = favoriteActiveIndexForHostRef.current >= 0 ? favoriteActiveIndexForHostRef.current : 0;
    const item = visibleItems[idx];
    if (!item || item.isFolder) {
      return;
    }
    void handlePasteFavorite(item);
  }

  function handleFavoriteNavigationKey(key: string): boolean {
    if (key === "Enter") {
      handleFavoriteKeyboardPaste();
      return true;
    }
    if (key === "Home" || key === "End") {
      if (visibleItems.length > 0) {
        setFavoriteActiveIndex(key === "Home" ? 0 : visibleItems.length - 1);
      }
      return true;
    }
    if (key === "ArrowLeft" || key === "ArrowRight") {
      cycleFavoriteCategory(key === "ArrowRight" ? 1 : -1);
      return true;
    }
    if (key === "ArrowUp" || key === "ArrowDown") {
      moveFavoriteListVertical(key === "ArrowDown" ? 1 : -1);
      return true;
    }
    return false;
  }

  dispatchFavoriteNavigationKeyForHostRef.current = (key): void => {
    if (!escapeLayerOpenRef.current) {
      handleFavoriteNavigationKey(key);
    }
  };

  function onFavoritePageKeyDownCapture(event: ReactKeyboardEvent<HTMLDivElement>): void {
    if (isComposingKeyboardEvent(event.nativeEvent)) return;
    if (!isEditableTextKeyboardTarget(event.target) && isSearchActivatorKey(event)) {
      event.preventDefault();
      requestAnimationFrame(() => {
        const el = favoritesToolbarSearchRef.current;
        if (!el) {
          return;
        }
        el.focus();
        const end = el.value.length;
        el.setSelectionRange(end, end);
      });
      return;
    }

    const domKb = event.nativeEvent as unknown as globalThis.KeyboardEvent;
    if (event.key === "Enter" && !domKb.repeat && !domKb.isComposing) {
      if (shouldDeferFavoriteEnterPaste(event)) {
        return;
      }
      event.preventDefault();
      handleFavoriteKeyboardPaste();
      return;
    }

    if (
      !isArrowNavigationKey(event.key) &&
      event.key !== "Home" &&
      event.key !== "End"
    ) {
      return;
    }
    if (isEditableTextKeyboardTarget(event.target)) {
      return;
    }
    if (hasArrowNavigationShortcutBlockingModifiers(event)) {
      return;
    }
    if (skipFavoriteKeyboardNavRef.current) {
      return;
    }

    if (handleFavoriteNavigationKey(event.key)) {
      event.preventDefault();
    }
  }

  async function refreshFavoritesAfterAdd(): Promise<void> {
    await loadFirstPage();
  }

  function openAddFavoriteDialog(): void {
    setFavoritesAddMenuOpen(false);
    setAddFavoriteDraftText("");
    setAddFavoriteDialogError("");
    setAddFavoriteDialogOpen(true);
  }

  function openAddFavoriteBatchDialog(): void {
    setFavoritesAddMenuOpen(false);
    setAddFavoriteBatchDraftText("");
    setAddFavoriteDialogError("");
    setAddFavoriteBatchDialogOpen(true);
  }

  function closeAddFavoriteDialog(): void {
    if (addFavoriteLoading) {
      return;
    }
    setAddFavoriteDialogOpen(false);
    setAddFavoriteDraftText("");
    setAddFavoriteDialogError("");
  }

  function closeAddFavoriteBatchDialog(): void {
    if (addFavoriteLoading) {
      return;
    }
    setAddFavoriteBatchDialogOpen(false);
    setAddFavoriteBatchDraftText("");
    setAddFavoriteDialogError("");
  }

  function handleOpenSuperPanelFromToolbar(): void {
    setFavoritesAddMenuOpen(false);
    setFavoritesSortPopupOpen(false);
    void handleOpenInSuperPanel();
  }

  function handleManageFoldersInPanelHint(): void {
    setFavoritesAddMenuOpen(false);
    setError("请在超级面板中右键添加收藏夹，或从侧栏管理文件夹结构");
    void handleOpenInSuperPanel();
  }

  async function submitAddFavoritePaths(paths: string[]): Promise<void> {
    if (paths.length === 0) {
      return;
    }
    try {
      setAddFavoriteLoading(true);
      setAddFavoriteDialogError("");
      setError("");
      const result = await clipApi.addFavoritePaths({ paths });
      if (!result.ok || result.count < 1) {
        setAddFavoriteDialogError("未能添加所选路径");
        return;
      }
      await refreshFavoritesAfterAdd();
    } catch (err) {
      setAddFavoriteDialogError((err as Error).message);
    } finally {
      setAddFavoriteLoading(false);
    }
  }

  async function handlePickAndAddFiles(): Promise<void> {
    setFavoritesAddMenuOpen(false);
    try {
      const pick = await clipApi.pickFiles();
      if (pick.cancelled || pick.paths.length === 0) {
        return;
      }
      await submitAddFavoritePaths(pick.paths);
    } catch (err) {
      setError((err as Error).message);
    }
  }

  async function handlePickAndAddDirectories(): Promise<void> {
    setFavoritesAddMenuOpen(false);
    try {
      const pick = await clipApi.pickDirectories();
      if (pick.cancelled || pick.paths.length === 0) {
        return;
      }
      await submitAddFavoritePaths(pick.paths);
    } catch (err) {
      setError((err as Error).message);
    }
  }

  async function handleAddFavoriteLink(): Promise<void> {
    setFavoritesAddMenuOpen(false);
    try {
      setAddFavoriteLoading(true);
      setError("");
      await clipApi.addFavoriteLink();
      await refreshFavoritesAfterAdd();
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setAddFavoriteLoading(false);
    }
  }

  function handleAddFavoriteActionHint(): void {
    setFavoritesAddMenuOpen(false);
    setError("请从 Quicker 面板上拖拽添加动作，或在超级面板中管理");
    void handleOpenInSuperPanel();
  }

  async function submitAddFavoriteBatch(): Promise<void> {
    const body = addFavoriteBatchDraftText.trim();
    if (!body) {
      setAddFavoriteDialogError("请输入要收藏的文本");
      return;
    }
    try {
      setAddFavoriteLoading(true);
      setAddFavoriteDialogError("");
      setError("");
      const result = await clipApi.addFavoriteTextItems({ text: body, lineByLine: true });
      if (!result.ok || result.count < 1) {
        setAddFavoriteDialogError("未能添加文本");
        return;
      }
      setAddFavoriteBatchDialogOpen(false);
      setAddFavoriteBatchDraftText("");
      await refreshFavoritesAfterAdd();
    } catch (err) {
      setAddFavoriteDialogError((err as Error).message);
    } finally {
      setAddFavoriteLoading(false);
    }
  }

  /** Creates a text clip via API then favorites it (same pipeline as favoriting from the clipboard page). */
  async function submitAddFavoriteFromDialog(): Promise<void> {
    const body = addFavoriteDraftText.trim();
    if (!body) {
      setAddFavoriteDialogError("请输入要收藏的文本");
      return;
    }

    try {
      setAddFavoriteLoading(true);
      setAddFavoriteDialogError("");
      setError("");
      const added = await clipApi.addTextForFavorites({ text: body, lineByLine: false });
      const clipId = added.createdIds?.[0];
      if (!added.ok || added.count < 1 || !clipId) {
        setAddFavoriteDialogError("创建剪贴板条目失败");
        return;
      }
      await clipApi.favorite(clipId);
      setAddFavoriteDialogOpen(false);
      setAddFavoriteDraftText("");
      await refreshFavoritesAfterAdd();
    } catch (err) {
      setAddFavoriteDialogError((err as Error).message);
    } finally {
      setAddFavoriteLoading(false);
    }
  }

  return (
    <div
      className="app clipboard-page favorites-page"
      data-clip-list-layout={listSettings.clipListLayoutDensity}
      data-clip-list-display={listSettings.resolvedAppearance.layout}
      data-clip-list-chrome={listSettings.resolvedAppearance.chrome}
      style={
        {
          "--clip-list-image-preview-max-height": `${listSettings.clipListImagePreviewMaxHeightPx}px`
        } as CSSProperties
      }
      tabIndex={-1}
      onKeyDownCapture={onFavoritePageKeyDownCapture}
    >
      <div className="toolbar toolbar-clipboard-search">
        <div className="clipboard-search-cluster">
          <div className="filter-popup-anchor favorites-toolbar-add-anchor" ref={favoritesAddMenuRef}>
            <button
              type="button"
              className="favorites-toolbar-add-btn"
              aria-label="添加"
              title="添加"
              disabled={addFavoriteLoading}
              aria-busy={addFavoriteLoading}
              aria-expanded={favoritesAddMenuOpen}
              aria-haspopup="menu"
              onClick={() => {
                listSettings.setBottomToolbarSettingsOpen(false);
                setFavoritesSortPopupOpen(false);
                setFavoritesAddMenuOpen((prev) => !prev);
              }}
            >
              <ClipListItemFaIcon glyph={faLightPlus} className="favorites-toolbar-add-icon" />
            </button>
            {favoritesAddMenuOpen ? (
              <FavoritesAddMenu
                onAddText={openAddFavoriteDialog}
                onManageFolders={handleManageFoldersInPanelHint}
                onAddAction={handleAddFavoriteActionHint}
                onAddCurrentLink={() => void handleAddFavoriteLink()}
                onAddFolders={() => void handlePickAndAddDirectories()}
                onAddFiles={() => void handlePickAndAddFiles()}
                onAddBatchText={openAddFavoriteBatchDialog}
              />
            ) : null}
          </div>
          <FilterBox
            value={query}
            onValueChange={setQuery}
            placeholder="搜索收藏内容..."
            inputRef={favoritesToolbarSearchRef}
            className="clipboard-toolbar-search-input"
          />
          <div className="filter-popup-anchor" ref={favoritesSortPopupRef}>
            <button
              type="button"
              className="clipboard-filter-trigger"
              aria-expanded={favoritesSortPopupOpen}
              aria-haspopup="dialog"
              onClick={() => {
                setFavoritesAddMenuOpen(false);
                setFavoritesSortPopupOpen((prev) => !prev);
              }}
            >
              排序
            </button>
            {favoritesSortPopupOpen && (
              <div className="favorites-view-panel" role="dialog" aria-label="排序设置">
                <div className="favorites-view-panel-section">
                  <div className="favorites-view-panel-title">排序方式</div>
                  <div className="favorites-view-panel-options">
                    <label>
                      <input
                        type="radio"
                        name="favoritesSortBy"
                        checked={sortBy === "updated"}
                        onChange={() => setSortBy("updated")}
                      />
                      按最近更新
                    </label>
                    <label>
                      <input
                        type="radio"
                        name="favoritesSortBy"
                        checked={sortBy === "title"}
                        onChange={() => setSortBy("title")}
                      />
                      按标题排序
                    </label>
                  </div>
                </div>
                <div className="favorites-view-panel-actions">
                  <button type="button" onClick={() => setFavoritesSortPopupOpen(false)}>
                    完成
                  </button>
                </div>
              </div>
            )}
          </div>
        </div>
      </div>

      <div className="toolbar toolbar-categories toolbar-categories--favorites">
        <div className="toolbar-categories-cluster">
          <div ref={categoryTabsRef} className="category-tabs" role="tablist" aria-label="收藏分类">
            {favoriteCategoryOptions.map((option, index) => (
              <button
                key={option.key}
                type="button"
                role="tab"
                aria-selected={category === option.key}
                className={[
                  category === option.key ? "is-active" : "",
                  isCategoryTabIconOnly(index, favoriteCategoryOptions.length) ? "category-tab--icon-only" : ""
                ]
                  .filter(Boolean)
                  .join(" ")}
                title={option.label}
                onClick={() => setCategory(option.key)}
              >
                <ClipListItemFaIcon className="category-tab-icon" glyph={favoriteCategoryGlyph(option.key)} />
                <span className="category-tab-text">{option.label}</span>
              </button>
            ))}
          </div>
        </div>
      </div>

      <div className="clipboard-page-body">
        <div className="clipboard-page-body-list">
          {!!error && (
            <div className="status" role="status">
              <span className="error" aria-live="polite">
                错误: {error}
              </span>
            </div>
          )}

          {/* Keep list-shell mounted across category/empty swaps so scrollbar + tab overflow stay stable. */}
          <div className="list-shell" onContextMenu={onFavoritesListShellContextMenu}>
            {loading && !hasLoadedOnce && items.length === 0 ? (
              <section className="favorites-empty" aria-busy="true" />
            ) : hasLoadedOnce && visibleItems.length === 0 ? (
              <section className="favorites-empty">
                <h3>暂无匹配收藏</h3>
                <p>可从剪贴板页收藏条目，或在超级面板中整理文件夹与动作。</p>
                <button type="button" className="favorites-empty-action" onClick={handleOpenSuperPanelFromToolbar}>
                  打开超级面板
                </button>
              </section>
            ) : (
              <ul ref={favoritesListboxRef} className="list" role="listbox" aria-label="收藏列表">
                {visibleItems.map((item, index) => (
                  <FavoriteListItemRow
                    key={item.id}
                    item={item}
                    index={index}
                    active={index === favoriteActiveIndex}
                    clipListImagePreviewMaxHeightPx={listSettings.clipListImagePreviewMaxHeightPx}
                    showProcess={listSettings.resolvedAppearance.showProcess}
                    showTime={listSettings.resolvedAppearance.showTime}
                    primaryAction={favoriteHoverPrimaryAction}
                    onClick={(_, event) => onFavoriteRowClick(item, index, event)}
                    onDoubleClick={(_, event) => onFavoriteRowDoubleClick(item, index, event)}
                    onContextMenu={(_, event) => openFavoriteItemContextMenu(item, index, event)}
                    onPrimaryAction={handleFavoritePrimaryAction}
                    onEdit={(id) => {
                      const target = visibleItems.find((x) => x.id === id);
                      if (target) {
                        openFavoriteEditor(target);
                      }
                    }}
                    onDelete={(id) => {
                      const target = visibleItems.find((x) => x.id === id);
                      if (target) {
                        void handleDelete(target);
                      }
                    }}
                    onOpenShellPath={(path) => void openFavoriteShellPath(path)}
                  />
                ))}
              </ul>
            )}
          </div>

          {hasMore && (
            <div className="favorites-load-more">
              <button type="button" disabled={loadingMore} onClick={() => void loadMore()}>
                加载更多
              </button>
            </div>
          )}
        </div>
      </div>

      <ClipBottomToolbar
        variant="favorites"
        total={total}
        loaded={visibleItems.length}
        settingsOpen={listSettings.bottomToolbarSettingsOpen}
        onSettingsOpenChange={listSettings.setBottomToolbarSettingsOpen}
        settingsPopupRef={listSettings.bottomToolbarSettingsPopupRef}
        clipListLayoutDensity={listSettings.clipListLayoutDensity}
        appearanceSlot={listSettings.appearanceSlot}
        customAppearance={listSettings.customAppearance}
        clipListImagePreviewMaxHeightPx={listSettings.clipListImagePreviewMaxHeightPx}
        clipListExecuteMode={listSettings.clipListExecuteMode}
        enableNoFocusMode={listSettings.enableNoFocusMode}
        dismissBehavior={listSettings.dismissBehavior}
        onLayoutDensityChange={listSettings.handleClipListLayoutDensityChange}
        onAppearanceSlotChange={listSettings.handleClipListAppearanceSlotChange}
        onCustomAppearanceChange={listSettings.handleCustomAppearanceChange}
        onCopyPresetToCustom={listSettings.handleCopyPresetToCustom}
        onImagePreviewMaxHeightChange={listSettings.handleClipListImagePreviewMaxHeightChange}
        onExecuteModeChange={listSettings.handleClipListExecuteModeChange}
        onEnableNoFocusModeChange={listSettings.handleEnableNoFocusModeChange}
        onDismissBehaviorChange={listSettings.handleDismissBehaviorChange}
        onOpenSuperPanel={handleOpenSuperPanelFromToolbar}
      />

      {draftIdParam && (
        <div className="favorites-rename-overlay" onDoubleClick={closeCollectDraftPopup}>
          <div
            className="favorites-rename-dialog"
            role="dialog"
            aria-modal="true"
            aria-label="收录到收藏"
            onDoubleClick={(event) => event.stopPropagation()}
          >
            <button
              type="button"
              className="favorites-rename-close"
              aria-label="关闭"
              onClick={closeCollectDraftPopup}
              disabled={collectSubmitting}
            >
              ×
            </button>
            <h3>收录到收藏</h3>
            {collectLoading ? (
              <p className="favorites-empty" aria-busy="true" />
            ) : collectError && !collectBundle ? (
              <>
                <p className="favorites-error">无法加载草稿：{collectError}</p>
                <div className="favorites-rename-actions">
                  <button type="button" onClick={closeCollectDraftPopup}>
                    关闭
                  </button>
                </div>
              </>
            ) : (
              <>
                {!!collectError && <p className="favorites-error">{collectError}</p>}
                {collectBundle && (
                  <p className="favorite-category-badge" style={{ marginBottom: 8 }}>
                    {collectBundle.detail.kind}
                  </p>
                )}
                <label className="favorites-collect-label">目标收藏夹</label>
                <FavorFolderPickerPopup
                  value={collectParentId}
                  rows={collectFolderRows}
                  onSelect={(row) => setCollectParentId(row.id)}
                  disabled={collectSubmitting}
                  stretch
                  ariaLabel="目标收藏夹"
                />
                <input
                  type="text"
                  value={collectTitle}
                  maxLength={200}
                  onChange={(event) => setCollectTitle(event.target.value)}
                  onKeyDown={(event) => {
                    if (isComposingKeyboardEvent(event.nativeEvent)) return;
                    if (event.key === "Enter") {
                      event.preventDefault();
                      void submitCollectDraft();
                    }
                  }}
                  placeholder="标题"
                  disabled={collectSubmitting}
                  autoFocus={!collectLoading && !!collectBundle}
                />
                <textarea
                  value={collectContent}
                  rows={5}
                  onChange={(event) => setCollectContent(event.target.value)}
                  placeholder="内容摘要"
                  disabled={collectSubmitting}
                />
                <div className="favorites-rename-actions">
                  <button
                    type="button"
                    onClick={closeCollectDraftPopup}
                    disabled={collectSubmitting}
                  >
                    取消
                  </button>
                  <button
                    type="button"
                    onClick={() => void submitCollectDraft()}
                    disabled={collectSubmitting}
                  >
                    {collectSubmitting ? "保存中..." : "确认收录"}
                  </button>
                </div>
              </>
            )}
          </div>
        </div>
      )}

      {addFavoriteBatchDialogOpen && (
        <div className="favorites-rename-overlay" onDoubleClick={closeAddFavoriteBatchDialog}>
          <div
            className="favorites-rename-dialog"
            role="dialog"
            aria-modal="true"
            aria-label="批量添加文本"
            onDoubleClick={(event) => event.stopPropagation()}
          >
            <button
              type="button"
              className="favorites-rename-close"
              aria-label="关闭"
              onClick={closeAddFavoriteBatchDialog}
              disabled={addFavoriteLoading}
            >
              ×
            </button>
            <h3>批量添加文本</h3>
            <p className="favorites-add-dialog-hint">一行一条收藏，空行会被忽略。</p>
            {!!addFavoriteDialogError && (
              <p className="favorites-error" style={{ marginBottom: 8 }}>
                {addFavoriteDialogError}
              </p>
            )}
            <textarea
              value={addFavoriteBatchDraftText}
              rows={8}
              onChange={(event) => setAddFavoriteBatchDraftText(event.target.value)}
              placeholder={"第一行\n第二行"}
              disabled={addFavoriteLoading}
              autoFocus
            />
            <div className="favorites-rename-actions">
              <button type="button" onClick={closeAddFavoriteBatchDialog} disabled={addFavoriteLoading}>
                取消
              </button>
              <button
                type="button"
                onClick={() => void submitAddFavoriteBatch()}
                disabled={addFavoriteLoading || !addFavoriteBatchDraftText.trim()}
              >
                {addFavoriteLoading ? "添加中…" : "确认添加"}
              </button>
            </div>
          </div>
        </div>
      )}

      {addFavoriteDialogOpen && (
        <div className="favorites-rename-overlay" onDoubleClick={closeAddFavoriteDialog}>
          <div
            className="favorites-rename-dialog"
            role="dialog"
            aria-modal="true"
            aria-label="添加收藏"
            onDoubleClick={(event) => event.stopPropagation()}
          >
            <button
              type="button"
              className="favorites-rename-close"
              aria-label="关闭"
              onClick={closeAddFavoriteDialog}
              disabled={addFavoriteLoading}
            >
              ×
            </button>
            <h3>添加收藏</h3>
            <p className="favorites-add-dialog-hint">
              将写入一条文本剪贴并加入收藏，与剪贴板页的「收藏」相同。
            </p>
            {!!addFavoriteDialogError && (
              <p className="favorites-error" style={{ marginBottom: 8 }}>
                {addFavoriteDialogError}
              </p>
            )}
            <textarea
              value={addFavoriteDraftText}
              rows={6}
              onChange={(event) => setAddFavoriteDraftText(event.target.value)}
              placeholder="输入要收藏的文本…"
              disabled={addFavoriteLoading}
              autoFocus
              onKeyDown={(event) => {
                if (isComposingKeyboardEvent(event.nativeEvent)) return;
                if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
                  event.preventDefault();
                  void submitAddFavoriteFromDialog();
                }
              }}
            />
            <div className="favorites-rename-actions">
              <button type="button" onClick={closeAddFavoriteDialog} disabled={addFavoriteLoading}>
                取消
              </button>
              <button
                type="button"
                onClick={() => void submitAddFavoriteFromDialog()}
                disabled={addFavoriteLoading || !addFavoriteDraftText.trim()}
              >
                {addFavoriteLoading ? "添加中…" : "确认添加"}
              </button>
            </div>
          </div>
        </div>
      )}

      <ClipContextMenuOverlay
        menu={contextMenu}
        onDismiss={() => setContextMenu(null)}
        menuRef={contextMenuRef}
        ariaLabel="收藏右键菜单"
      />
      <FavoriteItemEditorDrawer
        open={favoriteEditorTarget != null}
        item={favoriteEditorTarget}
        onClose={closeFavoriteEditor}
        onSaved={() => {
          void loadFirstPage();
        }}
      />
      {deleteConfirmDialog}
    </div>
  );
}
