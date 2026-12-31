import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type MouseEvent as ReactMouseEvent,
  type PointerEvent as ReactPointerEvent
} from "react";
import { useSearchParams } from "react-router-dom";
import {
  clipApi,
  type FavorItemDto,
  type PanelAppearanceDto,
  type PanelItemDto,
  type PanelPageResponse
} from "../core/apiClient";
import { getExecutionSourceHandle } from "../core/clipHostExecutionContext";
import { postPanelHostChrome, postPanelHostCommand } from "../core/panelHostChrome";
import { normalizePanelStyleClass } from "./settingsPanelStyleField";
import { isCtrlSelectionClick, isShiftSelectionClick } from "../core/selectionModifiers";
import {
  ClipContextMenuOverlay,
  openClipContextMenuAt,
  useClipContextMenuDismiss,
  type ClipContextMenuState
} from "./clipContextMenu";
import { useFavoriteDeleteConfirm } from "./useFavoriteDeleteConfirm";
import { FavoriteTitleRenameDialog } from "./FavoriteTitleRenameDialog";
import { useFavoriteTitleRenameSession } from "./useFavoriteTitleRenameSession";
import { withUnknownFavorOperation } from "../core/pendingFavorOperation";
import {
  buildPanelItemContextMenuEntries,
  buildPanelSelectionContextMenuEntries,
  buildPanelShellContextMenuEntries
} from "./panelContextMenu";
import { PanelFavoriteAddDialogs, type PanelAddDialogKind } from "./PanelFavoriteAddDialogs";
import { IconControl } from "./IconControl";
import { faLightFolder } from "./clipListItemFaIcons";
import { ClipListItemFaIcon } from "./clipListItemFaIcons";
import { resolvePanelNavRowAtPoint } from "../core/panelNavDragUtils";
import {
  computeBatchReorderIds,
  resolvePanelDragSourceIds,
  resolveVerticalDropZone
} from "../core/sortableGapPreview";
import {
  normalizePanelItemClickAction,
  shouldRunPanelFavoriteViaPaste,
  tryOpenPanelFavoriteLocally
} from "./panelItemActivate";

export type PanelContentProps = {
  favorId: string;
  /** When set (overview page), folder navigation is controlled by the parent instead of URL alone. */
  folderId?: string | null;
  /** When true, sync title/back to WPF host chrome (ClipHost WebView). */
  hostEmbed?: boolean;
  /** Overview: sync folder changes to the sidebar without reloading nav on every page fetch. */
  onFolderChange?: (folderId: string | null) => void;
  /** Overview: refresh left nav only when favorites structure changes (add/delete folder). */
  onNavStructureChanged?: () => void;
  /** Valid sidebar folder ids for drag-to-move from the item grid. */
  navDropFolderIds?: Set<string>;
  onItemDragOverNav?: (navFolderId: string | null) => void;
  onItemDragActiveChange?: (active: boolean) => void;
  onMoveItemToNav?: (itemId: string, targetFolderId: string) => Promise<void>;
};

function resolvePanelStyle(appearance: PanelAppearanceDto): string {
  return normalizePanelStyleClass(appearance.panelStyle);
}

function iconSizeForPanelStyle(style: string, appearance: PanelAppearanceDto): number {
  if (style === "PanelStyle4") {
    return Math.round(appearance.onlyIconSize);
  }
  if (style === "PanelStyle1") {
    return Math.round(Math.min(appearance.bigIconWidth, appearance.bigIconHeight) * 0.55);
  }
  return Math.round(Math.max(16, appearance.smallIconFontSize * 1.25));
}

function toFavorItemDto(item: PanelItemDto): FavorItemDto {
  return {
    id: item.id,
    parentId: "",
    title: item.title,
    summary: item.summary,
    kind: item.kind,
    isFolder: item.isFolder,
    actionIcon: !item.isFolder && /^(QuickerAction|ActionClipItem)$/i.test(item.kind) ? item.icon : undefined,
    childrenCount: 0,
    createTime: "",
    updateTime: ""
  };
}

type PanelPointerDragState = {
  sourceIds: string[];
  pointerId: number;
  startX: number;
  startY: number;
  dragging: boolean;
  targetId: string | null;
  targetZone: "before" | "after" | null;
  navTargetId: string | null;
  sourceElement: HTMLButtonElement | null;
};

const PANEL_ITEM_DRAG_THRESHOLD_PX = 10;

type PanelItemDropTarget = {
  targetId: string;
  zone: "before" | "after";
};

export function PanelContent({
  favorId,
  folderId: folderIdProp,
  hostEmbed = false,
  onFolderChange,
  onNavStructureChanged,
  navDropFolderIds,
  onItemDragOverNav,
  onItemDragActiveChange,
  onMoveItemToNav
}: PanelContentProps): JSX.Element {
  const [searchParams, setSearchParams] = useSearchParams();
  const folderIdFromUrl = searchParams.get("folderId");
  const folderId = folderIdProp !== undefined ? folderIdProp : folderIdFromUrl;
  const pageLifetimeRef = useRef({ favorId, folderId });
  const pageMountedRef = useRef(false);
  const pageRequestSeqRef = useRef(0);
  if (pageLifetimeRef.current.favorId !== favorId || pageLifetimeRef.current.folderId !== folderId) {
    pageLifetimeRef.current = { favorId, folderId };
  }
  const shellRef = useRef<HTMLDivElement | null>(null);
  const contextMenuRef = useRef<HTMLDivElement | null>(null);
  const pointerDragRef = useRef<PanelPointerDragState | null>(null);
  const suppressNextClickRef = useRef(false);
  const suppressClickTimerRef = useRef<number | null>(null);

  const [page, setPage] = useState<PanelPageResponse | null>(null);
  const [error, setError] = useState<string>("");
  const [busyId, setBusyId] = useState<string | null>(null);
  const panelInvokeLockRef = useRef(false);
  const [contextMenu, setContextMenu] = useState<ClipContextMenuState | null>(null);
  const [draggingSourceIds, setDraggingSourceIds] = useState<string[] | null>(null);
  const [dragDropTarget, setDragDropTarget] = useState<PanelItemDropTarget | null>(null);
  const [addDialog, setAddDialog] = useState<PanelAddDialogKind>(null);
  const [addLoading, setAddLoading] = useState(false);
  const [addDialogError, setAddDialogError] = useState("");
  const [addTextDraft, setAddTextDraft] = useState("");
  const [addBatchDraft, setAddBatchDraft] = useState("");
  const [addFolderTitle, setAddFolderTitle] = useState("");
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [activeIndex, setActiveIndexState] = useState(-1);
  const [anchorIndex, setAnchorIndex] = useState(-1);
  const activeIndexForHostRef = useRef(activeIndex);

  function setActiveIndex(index: number): void {
    // Native key events can arrive before React commits the previous selection.
    activeIndexForHostRef.current = index;
    setActiveIndexState(index);
  }

  useClipContextMenuDismiss(contextMenu, () => setContextMenu(null), contextMenuRef);
  const { confirmFolderDelete, deleteConfirmDialog } = useFavoriteDeleteConfirm();
  const deleteInFlightRef = useRef(false);

  const panelItems = page?.items ?? [];
  const hasMultiSelection = selectedIds.length > 1;
  const canReorderChildren = page?.canReorderChildren !== false;

  useEffect(() => {
    setSelectedIds([]);
    setActiveIndex(-1);
    setAnchorIndex(-1);
  }, [favorId, folderId, page?.currentFavorId]);

  useEffect(() => {
    void clipApi.getConfig().catch(() => {
      /* theme sync is best-effort */
    });
  }, []);

  useEffect(() => {
    pageMountedRef.current = true;
    return () => {
      pageMountedRef.current = false;
      pageRequestSeqRef.current++;
    };
  }, []);

  const loadPage = useCallback(async () => {
    const lifetime = pageLifetimeRef.current;
    if (!pageMountedRef.current || lifetime.favorId !== favorId || lifetime.folderId !== folderId) return;
    const requestSeq = ++pageRequestSeqRef.current;
    const isCurrent = (): boolean => pageMountedRef.current
      && pageLifetimeRef.current === lifetime && pageRequestSeqRef.current === requestSeq;
    if (!favorId) {
      setError("缺少 favorId");
      setPage(null);
      return;
    }

    setError("");
    try {
      const data = await clipApi.getPanelPage(favorId, folderId);
      // A keyed directory change unmounts the old content, but its promise still
      // settles. Protect shared host chrome as well as this component's state.
      if (!isCurrent()) return;
      setPage(data);
      postPanelHostChrome(data.title, data.canGoBack, data.currentFavorId);
    } catch (e) {
      if (!isCurrent()) return;
      setPage(null);
      setError(e instanceof Error ? e.message : String(e));
    }
  }, [favorId, folderId]);

  useEffect(() => {
    void loadPage();
  }, [loadPage]);

  const navigateFolder = useCallback(
    (nextFolderId: string | null) => {
      const normalized =
        nextFolderId && nextFolderId !== favorId ? nextFolderId : null;
      if (onFolderChange) {
        onFolderChange(normalized);
        return;
      }
      const next = new URLSearchParams(searchParams);
      next.set("favorId", favorId);
      if (hostEmbed) {
        next.set("embed", "1");
      }
      if (normalized) {
        next.set("folderId", normalized);
      } else {
        next.delete("folderId");
      }
      setSearchParams(next, { replace: false });
    },
    [favorId, hostEmbed, onFolderChange, searchParams, setSearchParams]
  );

  const onBackRef = useRef<() => void>(() => undefined);

  const onBack = useCallback(() => {
    if (!page?.canGoBack) {
      return;
    }
    const parentId = page.parentFolderId;
    if (parentId && parentId !== page.rootFavorId) {
      navigateFolder(parentId);
      return;
    }
    navigateFolder(null);
  }, [navigateFolder, page]);
  onBackRef.current = onBack;

  useEffect(() => {
    if (!hostEmbed) {
      return;
    }
    const onHostBack = (): void => {
      onBackRef.current();
    };
    const onHostRefresh = (): void => {
      void loadPage();
    };
    window.addEventListener("panel-host-back", onHostBack);
    window.addEventListener("panel-host-refresh", onHostRefresh);
    return () => {
      window.removeEventListener("panel-host-back", onHostBack);
      window.removeEventListener("panel-host-refresh", onHostRefresh);
    };
  }, [hostEmbed, loadPage]);

  useEffect(() => {
    const onContentRefresh = (): void => {
      void loadPage();
    };
    window.addEventListener("panel-content-refresh", onContentRefresh);
    return () => window.removeEventListener("panel-content-refresh", onContentRefresh);
  }, [loadPage]);

  useEffect(() => {
    const handleSelectAll = (event: globalThis.KeyboardEvent): void => {
      const isCtrl = event.ctrlKey || event.metaKey;
      if (!isCtrl || (event.key !== "a" && event.key !== "A")) {
        return;
      }
      const target = event.target as HTMLElement | null;
      if (target?.closest(".favorites-rename-overlay, .clip-item-editor-overlay, .panel-favorite-add-dialog")) {
        return;
      }
      if (!shellRef.current?.contains(target) && target !== document.body) {
        return;
      }
      event.preventDefault();
      if (panelItems.length === 0) {
        return;
      }
      setSelectedIds(panelItems.map((x) => x.id));
      setActiveIndex(0);
      setAnchorIndex(0);
    };

    window.addEventListener("keydown", handleSelectAll, true);
    return () => window.removeEventListener("keydown", handleSelectAll, true);
  }, [panelItems]);

  useEffect(() => {
    return () => {
      if (suppressClickTimerRef.current !== null) {
        window.clearTimeout(suppressClickTimerRef.current);
      }
    };
  }, []);

  const panelStyle = useMemo(() => {
    if (!page) {
      return "PanelStyle2";
    }
    return resolvePanelStyle(page.appearance);
  }, [page]);

  const panelIconSize = useMemo(() => {
    if (!page) {
      return 20;
    }
    return iconSizeForPanelStyle(panelStyle, page.appearance);
  }, [page, panelStyle]);

  const onItemActivate = useCallback(
    async (item: PanelItemDto) => {
      if (!favorId || panelInvokeLockRef.current) {
        return;
      }

      setError("");
      const favorDto = toFavorItemDto(item);
      const clickAction = item.isFolder
        ? normalizePanelItemClickAction(page?.appearance?.folderDefaultClickAction)
        : normalizePanelItemClickAction(page?.appearance?.fileDefaultClickAction);

      if (item.isFolder && (clickAction === "Open" || clickAction === "Paste")) {
        navigateFolder(item.id);
        return;
      }

      panelInvokeLockRef.current = true;
      setBusyId(item.id);
      try {
        if (clickAction === "Copy") {
          await clipApi.copyFavorite(item.id);
          return;
        }

        if (clickAction === "Paste") {
          await clipApi.pasteFavorite(item.id, { sourceHandle: getExecutionSourceHandle() });
          return;
        }

        if (await tryOpenPanelFavoriteLocally(favorDto, navigateFolder)) {
          return;
        }

        if (shouldRunPanelFavoriteViaPaste(favorDto)) {
          await clipApi.pasteFavorite(item.id, { sourceHandle: getExecutionSourceHandle() });
          return;
        }

        const result = await clipApi.invokePanelItem(item.id, favorId, {
          sourceWindowHandle: getExecutionSourceHandle()
        });
        if (result.action === "navigate" && result.navigateFolderId) {
          navigateFolder(result.navigateFolderId);
          return;
        }
        if (result.action === "executed") {
          return;
        }
        await loadPage();
      } catch (e) {
        setError(e instanceof Error ? e.message : String(e));
      } finally {
        panelInvokeLockRef.current = false;
        setBusyId(null);
      }
    },
    [
      favorId,
      loadPage,
      navigateFolder,
      page?.appearance?.fileDefaultClickAction,
      page?.appearance?.folderDefaultClickAction
    ]
  );

  const selectSingle = useCallback((index: number) => {
    if (index < 0 || index >= panelItems.length) {
      return;
    }
    const id = panelItems[index].id;
    setSelectedIds([id]);
    setActiveIndex(index);
    setAnchorIndex(index);
  }, [panelItems]);

  const toggleAt = useCallback((index: number) => {
    if (index < 0 || index >= panelItems.length) {
      return;
    }
    const id = panelItems[index].id;
    setSelectedIds((prev) => (prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id]));
    setActiveIndex(index);
    if (anchorIndex < 0) {
      setAnchorIndex(index);
    }
  }, [anchorIndex, panelItems]);

  const selectRange = useCallback((from: number, to: number) => {
    if (panelItems.length === 0) {
      return;
    }
    const start = Math.max(0, Math.min(from, to));
    const end = Math.min(panelItems.length - 1, Math.max(from, to));
    const ids: string[] = [];
    for (let i = start; i <= end; i += 1) {
      ids.push(panelItems[i].id);
    }
    setSelectedIds(ids);
    setActiveIndex(to);
  }, [panelItems]);

  const clearSelection = useCallback(() => {
    setSelectedIds([]);
    setAnchorIndex(-1);
    setActiveIndex(panelItems.length > 0 ? 0 : -1);
  }, [panelItems.length]);

  const pasteFavoriteIds = useCallback(async (ids: string[]) => {
    const sourceHandle = getExecutionSourceHandle();
    for (const id of ids) {
      const row = panelItems.find((x) => x.id === id);
      if (!row || row.isFolder) {
        continue;
      }
      await clipApi.pasteFavorite(id, { sourceHandle });
    }
  }, [panelItems]);

  const copyFavoriteIds = useCallback(async (ids: string[]) => {
    for (const id of ids) {
      const row = panelItems.find((x) => x.id === id);
      if (!row || row.isFolder) {
        continue;
      }
      await clipApi.copyFavorite(id);
    }
  }, [panelItems]);

  const deleteFavoriteIds = useCallback(
    async (ids: string[]) => {
      if (ids.length === 0 || deleteInFlightRef.current) {
        return;
      }
      deleteInFlightRef.current = true;
      try {
        const deleted = await withUnknownFavorOperation(async (owner) => {
          const tree = await clipApi.getFavoriteTree();
          for (const id of ids) {
            const item = tree.items[id];
            if (!item) {
              continue;
            }

            const confirmed = await confirmFolderDelete(item, tree.items);
            if (!confirmed) {
              return false;
            }
          }

          for (const id of ids)
            await owner.write(() => clipApi.deleteFavorite(id));
          return true;
        });
        if (!deleted) return;

        setSelectedIds((prev) => prev.filter((x) => !ids.includes(x)));
        await loadPage();
        onNavStructureChanged?.();
      } finally {
        deleteInFlightRef.current = false;
      }
    },
    [confirmFolderDelete, loadPage, onNavStructureChanged]
  );

  const onItemClick = useCallback(
    (index: number, event: ReactMouseEvent<HTMLButtonElement>) => {
      if (suppressNextClickRef.current) {
        event.preventDefault();
        event.stopPropagation();
        return;
      }

      const pointer = event.nativeEvent;
      if (isShiftSelectionClick(pointer)) {
        const start = anchorIndex >= 0 ? anchorIndex : index;
        selectRange(start, index);
        return;
      }

      if (isCtrlSelectionClick(pointer)) {
        toggleAt(index);
        return;
      }

      selectSingle(index);
      const item = panelItems[index];
      if (item) {
        void onItemActivate(item);
      }
    },
    [anchorIndex, onItemActivate, panelItems, selectRange, selectSingle, toggleAt]
  );

  useEffect(() => {
    if (!hostEmbed) {
      return;
    }

    const isTypingTarget = (target: EventTarget | null): boolean => {
      const el = target as HTMLElement | null;
      if (!el) {
        return false;
      }
      return Boolean(
        el.closest(
          "input, textarea, select, [contenteditable='true'], .favorites-rename-overlay, .clip-item-editor-overlay, .panel-favorite-add-dialog"
        )
      );
    };

    const handleHostNavigation = (event: globalThis.KeyboardEvent): void => {
      if (isTypingTarget(event.target)) {
        return;
      }
      if (event.ctrlKey || event.metaKey || event.altKey) {
        return;
      }
      if (panelItems.length === 0) {
        return;
      }

      const moveActive = (next: number): void => {
        event.preventDefault();
        const clamped = Math.max(0, Math.min(panelItems.length - 1, next));
        selectSingle(clamped);
      };

      const index = activeIndexForHostRef.current;
      switch (event.key) {
        case "ArrowDown":
        case "ArrowRight":
          moveActive(index < 0 ? 0 : index + 1);
          return;
        case "ArrowUp":
        case "ArrowLeft":
          moveActive(index < 0 ? panelItems.length - 1 : index - 1);
          return;
        case "Home":
          moveActive(0);
          return;
        case "End":
          moveActive(panelItems.length - 1);
          return;
        case "Enter": {
          if (index < 0 || index >= panelItems.length) {
            return;
          }
          event.preventDefault();
          void onItemActivate(panelItems[index]);
          return;
        }
        default:
          return;
      }
    };

    window.addEventListener("keydown", handleHostNavigation, true);
    return () => window.removeEventListener("keydown", handleHostNavigation, true);
  }, [hostEmbed, onItemActivate, panelItems, selectSingle]);

  const {
    target: renameTarget,
    title: renameTitle,
    setTitle: setRenameTitle,
    busy: renameBusy,
    open: openRenameTarget,
    close: closeRenamePopup,
    submit: submitRename
  } = useFavoriteTitleRenameSession(
    async () => { await loadPage(); onNavStructureChanged?.(); },
    (error) => setError(error instanceof Error ? error.message : String(error))
  );
  const openRenamePopup = useCallback((item: PanelItemDto) => {
    openRenameTarget({ id: item.id, title: item.title });
  }, [openRenameTarget]);

  /** Match GET /panel?folderId= — sidebar selection, not a possibly stale page snapshot. */
  const addTargetFolderId = folderId?.trim() ? folderId.trim() : favorId;

  const refreshAfterAdd = useCallback(async () => {
    await loadPage();
    onNavStructureChanged?.();
  }, [loadPage, onNavStructureChanged]);

  const closeAddDialog = useCallback(() => {
    if (addLoading) {
      return;
    }
    setAddDialog(null);
    setAddDialogError("");
    setAddTextDraft("");
    setAddBatchDraft("");
    setAddFolderTitle("");
  }, [addLoading]);

  const submitAddPaths = useCallback(
    async (paths: string[]) => {
      if (paths.length === 0 || !addTargetFolderId) {
        return;
      }
      try {
        setAddLoading(true);
        setAddDialogError("");
        const result = await clipApi.addFavoritePaths({ paths, parentId: addTargetFolderId });
        if (!result.ok || result.count < 1) {
          setAddDialogError("未能添加所选路径");
          return;
        }
        await refreshAfterAdd();
      } catch (e) {
        setError(e instanceof Error ? e.message : String(e));
      } finally {
        setAddLoading(false);
      }
    },
    [addTargetFolderId, refreshAfterAdd]
  );

  const submitAddText = useCallback(async () => {
    const body = addTextDraft.trim();
    if (!body || !addTargetFolderId) {
      setAddDialogError("请输入要收藏的文本");
      return;
    }
    try {
      setAddLoading(true);
      setAddDialogError("");
      const result = await clipApi.addFavoriteTextItems({
        text: body,
        lineByLine: false,
        parentId: addTargetFolderId
      });
      if (!result.ok || result.count < 1) {
        setAddDialogError("未能添加文本");
        return;
      }
      setAddDialog(null);
      setAddTextDraft("");
      await refreshAfterAdd();
    } catch (e) {
      setAddDialogError(e instanceof Error ? e.message : String(e));
    } finally {
      setAddLoading(false);
    }
  }, [addTextDraft, addTargetFolderId, refreshAfterAdd]);

  const submitAddBatch = useCallback(async () => {
    const body = addBatchDraft.trim();
    if (!body || !addTargetFolderId) {
      setAddDialogError("请输入要收藏的文本");
      return;
    }
    try {
      setAddLoading(true);
      setAddDialogError("");
      const result = await clipApi.addFavoriteTextItems({
        text: body,
        lineByLine: true,
        parentId: addTargetFolderId
      });
      if (!result.ok || result.count < 1) {
        setAddDialogError("未能添加文本");
        return;
      }
      setAddDialog(null);
      setAddBatchDraft("");
      await refreshAfterAdd();
    } catch (e) {
      setAddDialogError(e instanceof Error ? e.message : String(e));
    } finally {
      setAddLoading(false);
    }
  }, [addBatchDraft, addTargetFolderId, refreshAfterAdd]);

  const submitAddFolder = useCallback(async () => {
    if (!addTargetFolderId) {
      return;
    }
    try {
      setAddLoading(true);
      setAddDialogError("");
      await clipApi.addFavoriteFolder({ title: addFolderTitle.trim(), parentId: addTargetFolderId });
      setAddDialog(null);
      setAddFolderTitle("");
      await refreshAfterAdd();
    } catch (e) {
      setAddDialogError(e instanceof Error ? e.message : String(e));
    } finally {
      setAddLoading(false);
    }
  }, [addFolderTitle, addTargetFolderId, refreshAfterAdd]);

  const openPanelAddTextDialog = useCallback((): void => {
    setAddDialogError("");
    setAddTextDraft("");
    setAddDialog("text");
  }, []);

  const openPanelAddBatchDialog = useCallback((): void => {
    setAddDialogError("");
    setAddBatchDraft("");
    setAddDialog("batch");
  }, []);

  const openPanelAddFolderDialog = useCallback((): void => {
    setAddDialogError("");
    setAddFolderTitle("");
    setAddDialog("folder");
  }, []);

  const openPanelAddLink = useCallback((): void => {
    void (async () => {
      try {
        setAddLoading(true);
        setError("");
        await clipApi.addFavoriteLink({ parentId: addTargetFolderId });
        await refreshAfterAdd();
      } catch (e) {
        setError(e instanceof Error ? e.message : String(e));
      } finally {
        setAddLoading(false);
      }
    })();
  }, [addTargetFolderId, refreshAfterAdd]);

  const openPanelAddFiles = useCallback((): void => {
    void (async () => {
      try {
        const pick = await clipApi.pickFiles();
        if (pick.cancelled || pick.paths.length === 0) {
          return;
        }
        await submitAddPaths(pick.paths);
      } catch (e) {
        setError(e instanceof Error ? e.message : String(e));
      }
    })();
  }, [submitAddPaths]);

  const openPanelAddDirectories = useCallback((): void => {
    void (async () => {
      try {
        const pick = await clipApi.pickDirectories();
        if (pick.cancelled || pick.paths.length === 0) {
          return;
        }
        await submitAddPaths(pick.paths);
      } catch (e) {
        setError(e instanceof Error ? e.message : String(e));
      }
    })();
  }, [submitAddPaths]);

  const openPanelAddActionHint = useCallback((): void => {
    setError("请从 Quicker 面板上拖拽添加动作");
  }, []);

  const openWebItemContextMenu = useCallback(
    (ev: ReactMouseEvent<HTMLElement>, item: PanelItemDto, index: number) => {
      ev.preventDefault();
      ev.stopPropagation();
      const clickedInSelection = selectedIds.includes(item.id);
      const ids = clickedInSelection && selectedIds.length > 0 ? selectedIds : [item.id];
      if (!clickedInSelection) {
        setSelectedIds([item.id]);
        setActiveIndex(index);
        setAnchorIndex(index);
      }

      const batchActions = {
        close: () => setContextMenu(null),
        onPasteIds: (targetIds: string[]) => {
          void pasteFavoriteIds(targetIds).catch((err: unknown) => {
            setError(err instanceof Error ? err.message : String(err));
          });
        },
        onCopyIds: (targetIds: string[]) => {
          void copyFavoriteIds(targetIds).catch((err: unknown) => {
            setError(err instanceof Error ? err.message : String(err));
          });
        },
        onDeleteIds: (targetIds: string[]) => {
          void deleteFavoriteIds(targetIds).catch((err: unknown) => {
            setError(err instanceof Error ? err.message : String(err));
          });
        }
      };

      if (ids.length > 1) {
        setContextMenu(openClipContextMenuAt(ev, buildPanelSelectionContextMenuEntries(ids, batchActions)));
        return;
      }

      const favorDto = toFavorItemDto(item);
      const entries = buildPanelItemContextMenuEntries(item, favorDto, {
        close: batchActions.close,
        onRename: openRenamePopup,
        onPaste: (row) => {
          batchActions.onPasteIds([row.id]);
        },
        onCopy: (row) => {
          batchActions.onCopyIds([row.id]);
        },
        onDelete: (row) => {
          batchActions.onDeleteIds([row.id]);
        },
        onOpenShellPath: (path) => {
          void clipApi.openShellPath(path).catch((err: unknown) => {
            setError(err instanceof Error ? err.message : String(err));
          });
        },
        onRevealShellPath: (path) => {
          void clipApi.revealShellPath(path).catch((err: unknown) => {
            setError(err instanceof Error ? err.message : String(err));
          });
        }
      });
      setContextMenu(openClipContextMenuAt(ev, entries));
    },
    [copyFavoriteIds, deleteFavoriteIds, openRenamePopup, pasteFavoriteIds, selectedIds]
  );

  const openWebShellContextMenu = useCallback(
    (ev: ReactMouseEvent<HTMLElement>) => {
      ev.preventDefault();
      void (async () => {
        let clipboardOptions: Awaited<
          ReturnType<typeof clipApi.getFavoriteClipboardPasteOptions>
        >["options"] = [];
        try {
          const preview = await clipApi.getFavoriteClipboardPasteOptions();
          clipboardOptions = preview.options ?? [];
        } catch {
          clipboardOptions = [];
        }

        const entries = buildPanelShellContextMenuEntries({
          close: () => setContextMenu(null),
          clipboardOptions,
          onPasteClipboard: (optionKey) => {
            void (async () => {
              try {
                const result = await clipApi.addFavoriteFromClipboard({
                  parentId: addTargetFolderId,
                  optionKey
                });
                if (!result.ok || result.count < 1) {
                  setError("剪贴板中没有可添加的内容");
                  return;
                }
                await refreshAfterAdd();
              } catch (e) {
                setError(e instanceof Error ? e.message : String(e));
              }
            })();
          },
          onAddText: openPanelAddTextDialog,
          onAddFavoriteFolder: openPanelAddFolderDialog,
          onAddBatchText: openPanelAddBatchDialog,
          onAddLink: openPanelAddLink,
          onAddFiles: openPanelAddFiles,
          onAddDirectories: openPanelAddDirectories,
          onAddActionHint: openPanelAddActionHint,
          onRefresh: () => {
            void refreshAfterAdd();
          }
        });
        setContextMenu(openClipContextMenuAt(ev, entries));
      })();
    },
    [addTargetFolderId, openPanelAddActionHint, openPanelAddBatchDialog, openPanelAddDirectories, openPanelAddFiles, openPanelAddFolderDialog, openPanelAddLink, openPanelAddTextDialog, refreshAfterAdd]
  );

  const onShellContextMenu = useCallback(
    (ev: ReactMouseEvent<HTMLElement>) => {
      if ((ev.target as HTMLElement).closest(".panel-item")) {
        return;
      }
      openWebShellContextMenu(ev);
    },
    [openWebShellContextMenu]
  );

  const onShellDoubleClick = useCallback(
    (ev: ReactMouseEvent) => {
      if ((ev.target as HTMLElement).closest(".panel-item")) {
        return;
      }
      if (page?.canGoBack) {
        onBack();
        return;
      }
      if (hostEmbed && page?.behavior.doubleClickClose) {
        postPanelHostCommand("close");
      }
    },
    [hostEmbed, onBack, page?.behavior.doubleClickClose, page?.canGoBack]
  );

  const reorderItems = useCallback(
    async (sourceIds: string[], targetId: string, zone: "before" | "after") => {
      if (!canReorderChildren || !page || sourceIds.length === 0) {
        return;
      }

      const orderedIds = page.items.map((item) => item.id);
      const nextIds = computeBatchReorderIds(orderedIds, sourceIds, targetId, zone);
      if (!nextIds) {
        return;
      }

      const itemById = new Map(page.items.map((item) => [item.id, item]));
      const reorderedItems = nextIds
        .map((id) => itemById.get(id))
        .filter((item): item is PanelItemDto => item != null);
      if (reorderedItems.length !== nextIds.length) {
        return;
      }

      const previousItems = page.items;
      try {
        await withUnknownFavorOperation(async (owner) => {
          setPage({ ...page, items: reorderedItems });
          await owner.write(() => clipApi.reorderPanelChildren({
            folderId: page.currentFavorId,
            orderedChildIds: nextIds
          }));
        });
      } catch (e) {
        setPage((current) => (current ? { ...current, items: previousItems } : current));
        setError(e instanceof Error ? e.message : String(e));
      }
    },
    [canReorderChildren, page]
  );

  const resolvePanelItemHitAtPoint = useCallback(
    (clientX: number, clientY: number): { itemId: string; rowRect: DOMRect } | null => {
      const shell = shellRef.current;
      if (!shell) {
        return null;
      }

      const element = document.elementFromPoint(clientX, clientY) as HTMLElement | null;
      const item = element?.closest<HTMLElement>(".panel-item[data-item-id]");
      if (!item || !shell.contains(item)) {
        return null;
      }

      const itemId = item.dataset.itemId ?? "";
      if (!itemId) {
        return null;
      }

      return { itemId, rowRect: item.getBoundingClientRect() };
    },
    []
  );

  const clearPointerDragState = useCallback(() => {
    pointerDragRef.current = null;
    setDraggingSourceIds(null);
    setDragDropTarget(null);
    onItemDragOverNav?.(null);
    onItemDragActiveChange?.(false);
  }, [onItemDragActiveChange, onItemDragOverNav]);

  const suppressClickAfterDrag = useCallback(() => {
    suppressNextClickRef.current = true;
    if (suppressClickTimerRef.current !== null) {
      window.clearTimeout(suppressClickTimerRef.current);
    }
    suppressClickTimerRef.current = window.setTimeout(() => {
      suppressNextClickRef.current = false;
      suppressClickTimerRef.current = null;
    }, 200);
  }, []);

  const onItemActivateRef = useRef(onItemActivate);
  onItemActivateRef.current = onItemActivate;
  const panelItemsRef = useRef(panelItems);
  panelItemsRef.current = panelItems;
  const selectedIdsRef = useRef(selectedIds);
  selectedIdsRef.current = selectedIds;
  const navDropFolderIdsRef = useRef(navDropFolderIds);
  navDropFolderIdsRef.current = navDropFolderIds;
  const onItemDragOverNavRef = useRef(onItemDragOverNav);
  onItemDragOverNavRef.current = onItemDragOverNav;
  const onItemDragActiveChangeRef = useRef(onItemDragActiveChange);
  onItemDragActiveChangeRef.current = onItemDragActiveChange;
  const onMoveItemToNavRef = useRef(onMoveItemToNav);
  onMoveItemToNavRef.current = onMoveItemToNav;
  const pageRef = useRef(page);
  pageRef.current = page;

  const onItemPointerDown = useCallback(
    (itemId: string, ev: ReactPointerEvent<HTMLButtonElement>) => {
      if (!canReorderChildren || busyId !== null || ev.button !== 0 || !ev.isPrimary) {
        return;
      }

      const sourceIds = resolvePanelDragSourceIds(
        panelItemsRef.current,
        itemId,
        selectedIdsRef.current
      );

      pointerDragRef.current = {
        sourceIds,
        pointerId: ev.pointerId,
        startX: ev.clientX,
        startY: ev.clientY,
        dragging: false,
        targetId: itemId,
        targetZone: null,
        navTargetId: null,
        sourceElement: ev.currentTarget
      };
    },
    [busyId, canReorderChildren]
  );

  useEffect(() => {
    const releaseCapture = (state: PanelPointerDragState, pointerId: number): void => {
      const el = state.sourceElement;
      if (el?.hasPointerCapture?.(pointerId)) {
        el.releasePointerCapture(pointerId);
      }
    };

    const onPointerMove = (ev: globalThis.PointerEvent): void => {
      const state = pointerDragRef.current;
      if (!state || ev.pointerId !== state.pointerId) {
        return;
      }

      const moved = Math.hypot(ev.clientX - state.startX, ev.clientY - state.startY);
      if (!state.dragging && moved < PANEL_ITEM_DRAG_THRESHOLD_PX) {
        return;
      }

      if (!state.dragging) {
        state.dragging = true;
        setDraggingSourceIds(state.sourceIds);
        onItemDragActiveChangeRef.current?.(Boolean(navDropFolderIdsRef.current?.size));
        state.sourceElement?.setPointerCapture?.(ev.pointerId);
      }

      ev.preventDefault();

      const sourceIdSet = new Set(state.sourceIds);
      const navTargetId = resolvePanelNavRowAtPoint(ev.clientX, ev.clientY);
      const navDropIds = navDropFolderIdsRef.current;
      const validNavTarget =
        navTargetId &&
        navDropIds?.has(navTargetId) &&
        !sourceIdSet.has(navTargetId) &&
        navTargetId !== pageRef.current?.currentFavorId
          ? navTargetId
          : null;

      if (validNavTarget) {
        state.navTargetId = validNavTarget;
        state.targetId = null;
        state.targetZone = null;
        onItemDragOverNavRef.current?.(validNavTarget);
        setDragDropTarget(null);
        return;
      }

      state.navTargetId = null;
      onItemDragOverNavRef.current?.(null);
      const hit = resolvePanelItemHitAtPoint(ev.clientX, ev.clientY);
      if (hit && !sourceIdSet.has(hit.itemId)) {
        const zone = resolveVerticalDropZone(hit.rowRect, ev.clientY);
        state.targetId = hit.itemId;
        state.targetZone = zone;
        setDragDropTarget({ targetId: hit.itemId, zone });
        return;
      }

      state.targetId = null;
      state.targetZone = null;
      setDragDropTarget(null);
    };

    const onPointerUp = (ev: globalThis.PointerEvent): void => {
      const state = pointerDragRef.current;
      if (!state || ev.pointerId !== state.pointerId) {
        return;
      }

      const { dragging, sourceIds, targetId, targetZone, navTargetId } = state;
      const sourceIdSet = new Set(sourceIds);
      releaseCapture(state, ev.pointerId);
      clearPointerDragState();

      if (!dragging) {
        return;
      }

      ev.preventDefault();
      suppressClickAfterDrag();

      if (navTargetId) {
        const move = onMoveItemToNavRef.current;
        const currentPage = pageRef.current;
        if (move && currentPage) {
          const previousItems = currentPage.items;
          const previousSelectedIds = selectedIdsRef.current;
          void (async () => {
            try {
              await withUnknownFavorOperation(async (owner) => {
                setPage({
                  ...currentPage,
                  items: currentPage.items.filter((item) => !sourceIdSet.has(item.id))
                });
                setSelectedIds((prev) => prev.filter((id) => !sourceIdSet.has(id)));
                for (const itemId of sourceIds)
                  await owner.write(() => move(itemId, navTargetId));
              });
            } catch (err: unknown) {
              setPage((current) => (current ? { ...current, items: previousItems } : current));
              setSelectedIds(previousSelectedIds);
              setError(err instanceof Error ? err.message : String(err));
            }
          })();
        }
        return;
      }

      if (targetId && !sourceIdSet.has(targetId) && targetZone) {
        void reorderItems(sourceIds, targetId, targetZone);
        return;
      }

      if (sourceIds.length === 1) {
        const item = panelItemsRef.current.find((row) => row.id === sourceIds[0]);
        if (item) {
          void onItemActivateRef.current(item);
        }
      }
    };

    const onPointerCancel = (ev: globalThis.PointerEvent): void => {
      const state = pointerDragRef.current;
      if (!state || ev.pointerId !== state.pointerId) {
        return;
      }

      releaseCapture(state, ev.pointerId);
      clearPointerDragState();
    };

    window.addEventListener("pointermove", onPointerMove, true);
    window.addEventListener("pointerup", onPointerUp, true);
    window.addEventListener("pointercancel", onPointerCancel, true);
    return () => {
      window.removeEventListener("pointermove", onPointerMove, true);
      window.removeEventListener("pointerup", onPointerUp, true);
      window.removeEventListener("pointercancel", onPointerCancel, true);
    };
  }, [clearPointerDragState, reorderItems, resolvePanelItemHitAtPoint, suppressClickAfterDrag]);

  const renderPanelItemRow = (item: PanelItemDto): JSX.Element => {
    const itemIndex = page?.items.findIndex((entry) => entry.id === item.id) ?? -1;
    const selected = selectedIds.includes(item.id);
    const active = itemIndex === activeIndex;
    const isDragging = draggingSourceIds?.includes(item.id) ?? false;
    const isDropBefore = dragDropTarget?.targetId === item.id && dragDropTarget.zone === "before";
    const isDropAfter = dragDropTarget?.targetId === item.id && dragDropTarget.zone === "after";

    return (
      <button
        key={item.id}
        type="button"
        role="option"
        aria-selected={selected}
        data-item-id={item.id}
        className={`panel-item${item.isFolder ? " is-folder" : ""}${selected ? " is-selected" : ""}${active ? " is-active" : ""}${busyId === item.id ? " is-busy" : ""}${isDragging ? " is-dragging" : ""}${isDropBefore ? " is-drop-before" : ""}${isDropAfter ? " is-drop-after" : ""}`}
        title={item.title}
        onClick={(ev) => onItemClick(itemIndex, ev)}
        onContextMenu={(ev) => {
          openWebItemContextMenu(ev, item, itemIndex);
        }}
        onPointerDown={(ev) => onItemPointerDown(item.id, ev)}
      >
        <span className="panel-item-icon" aria-hidden="true">
          {item.isFolder ? (
            <ClipListItemFaIcon glyph={faLightFolder} className="panel-item-fa" />
          ) : (
            <IconControl file={item.icon ?? undefined} kind={item.kind} size={panelIconSize} />
          )}
        </span>
        <span className="panel-item-title">{item.title}</span>
      </button>
    );
  };

  if (!favorId) {
    return (
      <div className="panel-page panel-page--empty" ref={shellRef}>
        <p>请从左侧选择一个面板。</p>
      </div>
    );
  }

  return (
    <div
      ref={shellRef}
      className={`panel-page panel-page--${panelStyle}`}
      data-panel-style={panelStyle}
      onContextMenu={onShellContextMenu}
      onDoubleClickCapture={onShellDoubleClick}
    >
      {error ? <div className="panel-error">{error}</div> : null}

      {!page && !error ? <div className="panel-loading" aria-busy="true" /> : null}

      {page ? (
        <div
          className={`panel-items${hasMultiSelection ? " panel-items--multi-select" : ""}${busyId ? " panel-items--busy" : ""}${draggingSourceIds?.length ? " panel-items--reordering" : ""}`}
          aria-busy={busyId !== null}
          role="listbox"
          aria-multiselectable="true"
          style={
            {
              "--panel-big-w": `${page.appearance.bigIconWidth}px`,
              "--panel-big-h": `${page.appearance.bigIconHeight}px`,
              "--panel-big-font": `${page.appearance.bigIconFontSize}px`,
              "--panel-small-font": `${page.appearance.smallIconFontSize}px`,
              "--panel-small-w": `${page.appearance.smallWidth}px`,
              "--panel-chip-max-w": `${Math.round(Math.max(page.appearance.smallWidth * 2.5, 320))}px`,
              "--panel-small-min-h": `${page.appearance.smallMinHeight}px`,
              "--panel-icon-only": `${page.appearance.onlyIconSize}px`
            } as CSSProperties
          }
        >
          {hasMultiSelection ? (
            <div className="panel-multi-actions" role="toolbar" aria-label="多选操作">
              <button
                type="button"
                onClick={() => {
                  void pasteFavoriteIds(selectedIds).catch((err: unknown) => {
                    setError(err instanceof Error ? err.message : String(err));
                  });
                }}
              >
                粘贴所选
              </button>
              <button
                type="button"
                onClick={() => {
                  void copyFavoriteIds(selectedIds).catch((err: unknown) => {
                    setError(err instanceof Error ? err.message : String(err));
                  });
                }}
              >
                复制所选
              </button>
              <button
                type="button"
                className="danger"
                onClick={() => {
                  void deleteFavoriteIds(selectedIds).catch((err: unknown) => {
                    setError(err instanceof Error ? err.message : String(err));
                  });
                }}
              >
                移除所选
              </button>
              <button type="button" onClick={clearSelection}>
                取消选择
              </button>
            </div>
          ) : null}
          {page.items.length === 0 ? (
            <div className="panel-empty">
              <span>暂无收藏项</span>
              <span className="panel-empty-hint">
                {canReorderChildren
                  ? "可从 Quicker 拖入动作，或右键添加"
                  : "此处的收藏项没有所属文件夹，不支持排序"}
              </span>
            </div>
          ) : (
            page.items.map((item) => renderPanelItemRow(item))
          )}
        </div>
      ) : null}

      <ClipContextMenuOverlay menu={contextMenu} onDismiss={() => setContextMenu(null)} menuRef={contextMenuRef} ariaLabel="超级面板" />

      <FavoriteTitleRenameDialog
        target={renameTarget}
        title={renameTitle}
        busy={renameBusy}
        heading="编辑"
        ariaLabel="编辑标题"
        onTitleChange={setRenameTitle}
        onClose={closeRenamePopup}
        onSubmit={submitRename}
      />

      <PanelFavoriteAddDialogs
        dialog={addDialog}
        addLoading={addLoading}
        addDialogError={addDialogError}
        addTextDraft={addTextDraft}
        addBatchDraft={addBatchDraft}
        addFolderTitle={addFolderTitle}
        onClose={closeAddDialog}
        onAddTextDraftChange={setAddTextDraft}
        onAddBatchDraftChange={setAddBatchDraft}
        onAddFolderTitleChange={setAddFolderTitle}
        onSubmitText={() => void submitAddText()}
        onSubmitBatch={() => void submitAddBatch()}
        onSubmitFolder={() => void submitAddFolder()}
      />
      {deleteConfirmDialog}
    </div>
  );
}
