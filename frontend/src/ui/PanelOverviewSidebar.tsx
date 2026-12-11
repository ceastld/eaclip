import {
  memo,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type MouseEvent as ReactMouseEvent,
  type PointerEvent as ReactPointerEvent
} from "react";
import { clipApi, type PanelLayoutResponse, type PanelNavEntryDto } from "../core/apiClient";
import { usePanelFavoriteShellMenu } from "../core/usePanelFavoriteShellMenu";
import {
  loadPanelNavTreeExpandedIds,
  prunePanelNavTreeExpandedIds,
  savePanelNavTreeExpandedIds
} from "../core/panelNavTreeExpandedStorage";
import {
  applyPanelNavDrop,
  computePanelNavEntriesAfterDrop,
  isValidPanelNavDrop,
  resolvePanelNavDropZone,
  type PanelNavDropTarget,
  type PanelNavDropZone
} from "../core/panelNavTreeDrop";
import {
  ancestorFolderIdsForNavTarget,
  collectExpandableFolderIds,
  PANEL_NAV_ROOT_FOLDER_ID
} from "../core/panelNavTreeUtils";
import {
  ClipContextMenuOverlay,
  openClipContextMenuAt,
  useClipContextMenuDismiss,
  type ClipContextMenuState
} from "./clipContextMenu";
import { IconControl } from "./IconControl";
import { faLightFolder, ClipListItemFaIcon } from "./clipListItemFaIcons";
import { PanelFavoriteAddDialogs } from "./PanelFavoriteAddDialogs";
import { FavoriteTitleRenameDialog } from "./FavoriteTitleRenameDialog";
import { useFavoriteTitleRenameSession } from "./useFavoriteTitleRenameSession";
import { withUnknownFavorOperation } from "../core/pendingFavorOperation";
import { PanelNavChevron } from "./PanelNavChevron";
import { buildPanelNavSidebarContextMenuEntries } from "./panelContextMenu";
import { useFavoriteDeleteConfirm } from "./useFavoriteDeleteConfirm";
import {
  isPanelDetachedOrphansView,
  PANEL_DETACHED_ORPHANS_FOLDER_ID,
  PANEL_DETACHED_ORPHANS_TITLE
} from "../core/panelNavigationIds";

export type PanelOverviewSidebarProps = {
  layout: PanelLayoutResponse;
  navWidth: number;
  isMultiRoot: boolean;
  panelRootId: string;
  activePanelId: string;
  activeFolderId: string | null;
  isPanelHomeActive: boolean;
  onNavigate: (panelRootId: string, folderId: string | null) => void;
  /** Optimistic nav tree patch after drag-drop (before API completes). */
  onOptimisticNavEntries?: (entries: PanelNavEntryDto[]) => void;
  onNavStructureChanged?: () => void;
  /** Highlight from panel-item drag hovering a nav folder. */
  externalDragOverNavId?: string | null;
  /** Panel content is dragging an item toward the sidebar. */
  externalItemDragActive?: boolean;
};

type PanelNavPointerDragState = {
  sourceId: string;
  pointerId: number;
  startX: number;
  startY: number;
  dragging: boolean;
  dropTarget: PanelNavDropTarget | null;
  expandHoverTargetId: string | null;
};

type PanelNavTreeNodeProps = {
  entry: PanelNavEntryDto;
  panelRootId: string;
  depth: number;
  isMultiRoot: boolean;
  activePanelId: string;
  activeFolderId: string | null;
  expandedIds: Set<string>;
  draggingNavId: string | null;
  navDropTarget: PanelNavDropTarget | null;
  externalDropNavId: string | null;
  suppressNavClickRef: React.MutableRefObject<boolean>;
  onToggleExpand: (folderId: string) => void;
  onNavigate: (panelRootId: string, folderId: string | null) => void;
  onNavRowContextMenu: (entry: PanelNavEntryDto, isRootRow: boolean, event: ReactMouseEvent<HTMLElement>) => void;
  onNavPointerDown: (favorItemId: string, ev: ReactPointerEvent<HTMLButtonElement>) => void;
};

const PanelNavTreeNode = memo(function PanelNavTreeNode(props: PanelNavTreeNodeProps): JSX.Element {
  const {
    entry,
    panelRootId,
    depth,
    isMultiRoot,
    activePanelId,
    activeFolderId,
    expandedIds,
    draggingNavId,
    navDropTarget,
    externalDropNavId,
    suppressNavClickRef,
    onToggleExpand,
    onNavigate,
    onNavRowContextMenu,
    onNavPointerDown
  } = props;

  const children = entry.children ?? [];
  const hasChildren = children.length > 0;
  const expanded = expandedIds.has(entry.favorItemId);
  const isRootRow = isMultiRoot && depth === 0;

  const isActive = isRootRow
    ? entry.favorItemId === activePanelId && !activeFolderId
    : entry.favorItemId === activeFolderId;

  const onChevronToggle = useCallback(
    (ev: ReactMouseEvent<HTMLButtonElement>) => {
      ev.stopPropagation();
      onToggleExpand(entry.favorItemId);
    },
    [entry.favorItemId, onToggleExpand]
  );

  const onRowClick = useCallback(() => {
    if (suppressNavClickRef.current) {
      return;
    }
    if (isRootRow) {
      onNavigate(entry.favorItemId, null);
      return;
    }
    onNavigate(panelRootId, entry.favorItemId);
  }, [entry.favorItemId, isRootRow, onNavigate, panelRootId, suppressNavClickRef]);

  const onRowPointerDown = useCallback(
    (ev: ReactPointerEvent<HTMLButtonElement>) => {
      onNavPointerDown(entry.favorItemId, ev);
    },
    [entry.favorItemId, onNavPointerDown]
  );

  const onRowContextMenu = useCallback(
    (event: ReactMouseEvent<HTMLElement>) => {
      onNavRowContextMenu(entry, isRootRow, event);
    },
    [entry, isRootRow, onNavRowContextMenu]
  );

  const twistieLabel = `${entry.title}，${expanded ? "折叠" : "展开"}`;
  const dropZone =
    navDropTarget?.targetId === entry.favorItemId
      ? navDropTarget.zone
      : externalDropNavId === entry.favorItemId
        ? "into"
        : null;
  const isDragging = draggingNavId === entry.favorItemId;
  const rowClassName = [
    "panel-nav-tree-row",
    isActive ? "is-active" : "",
    isDragging ? "is-dragging" : "",
    dropZone === "before" ? "is-drop-before" : "",
    dropZone === "after" ? "is-drop-after" : "",
    dropZone === "into" ? "is-drop-into" : ""
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <li className="panel-nav-tree-node" role="treeitem" aria-expanded={hasChildren ? expanded : undefined}>
      <div
        className={rowClassName}
        style={{ paddingLeft: `${4 + depth * 12}px` }}
        data-nav-favor-id={entry.favorItemId}
        onContextMenu={onRowContextMenu}
      >
        <button
          type="button"
          className="panel-nav-tree-row-hit"
          onClick={onRowClick}
          onPointerDown={onRowPointerDown}
        >
          <span className="panel-nav-tree-icon" aria-hidden="true">
            {entry.icon ? (
              <IconControl file={entry.icon} kind="Favorites" size={16} />
            ) : (
              <ClipListItemFaIcon glyph={faLightFolder} className="panel-item-fa" />
            )}
          </span>
          <span className="panel-nav-tree-label">{entry.title}</span>
        </button>
        {hasChildren ? (
          <PanelNavChevron expanded={expanded} onToggle={onChevronToggle} label={twistieLabel} />
        ) : null}
      </div>
      {hasChildren && expanded ? (
        <ul className="panel-nav-tree-children" role="group">
          {children.map((child) => (
            <PanelNavTreeNode
              key={child.favorItemId}
              entry={child}
              panelRootId={panelRootId}
              depth={depth + 1}
              isMultiRoot={isMultiRoot}
              activePanelId={activePanelId}
              activeFolderId={activeFolderId}
              expandedIds={expandedIds}
              draggingNavId={draggingNavId}
              navDropTarget={navDropTarget}
              externalDropNavId={externalDropNavId}
              suppressNavClickRef={suppressNavClickRef}
              onToggleExpand={onToggleExpand}
              onNavigate={onNavigate}
              onNavRowContextMenu={onNavRowContextMenu}
              onNavPointerDown={onNavPointerDown}
            />
          ))}
        </ul>
      ) : null}
    </li>
  );
});

function panelNavDropZoneHint(zone: PanelNavDropZone | null): string {
  switch (zone) {
    case "before":
      return "放到目标前面（同级）";
    case "after":
      return "放到目标后面（同级）";
    case "into":
      return "放入目标收藏夹（子级）";
    default:
      return "拖到行上：上/下缘为同级，中间为放入";
  }
}

export const PanelOverviewSidebar = memo(function PanelOverviewSidebar(
  props: PanelOverviewSidebarProps
): JSX.Element {
  const {
    layout,
    navWidth,
    isMultiRoot,
    panelRootId,
    activePanelId,
    activeFolderId,
    isPanelHomeActive,
    onNavigate,
    onOptimisticNavEntries,
    onNavStructureChanged,
    externalDragOverNavId = null,
    externalItemDragActive = false
  } = props;

  const addTargetFolderId = activeFolderId?.trim() ? activeFolderId.trim() : activePanelId;

  const [contextMenu, setContextMenu] = useState<ClipContextMenuState | null>(null);
  const contextMenuRef = useRef<HTMLDivElement | null>(null);
  const [navError, setNavError] = useState("");
  const { confirmFolderDeleteById, deleteConfirmDialog } = useFavoriteDeleteConfirm();
  const deleteInFlightRef = useRef(false);

  const sidebarRef = useRef<HTMLElement>(null);
  const pointerDragRef = useRef<PanelNavPointerDragState | null>(null);
  const expandHoverTimerRef = useRef<number | null>(null);
  const suppressNavClickRef = useRef(false);
  const suppressNavClickTimerRef = useRef<number | null>(null);
  const [draggingNavId, setDraggingNavId] = useState<string | null>(null);
  const [navDropTarget, setNavDropTarget] = useState<PanelNavDropTarget | null>(null);
  const externalDropNavId = externalDragOverNavId;

  const showDetachedOrphansNav = (layout.detachedOrphansCount ?? 0) > 0;
  const isDetachedOrphansActive = isPanelDetachedOrphansView(activeFolderId);

  useClipContextMenuDismiss(contextMenu, () => setContextMenu(null), contextMenuRef);

  const shellMenu = usePanelFavoriteShellMenu({
    addTargetFolderId,
    onAfterMutation: async () => {
      onNavStructureChanged?.();
    },
    setContextMenu,
    onError: setNavError
  });

  const expandableIds = useMemo(() => {
    const ids = collectExpandableFolderIds(layout.navEntries);
    if (layout.showPanelHomeNav && layout.navEntries.length > 0) {
      ids.add(panelRootId);
    }
    return ids;
  }, [layout.navEntries, layout.showPanelHomeNav, panelRootId]);

  const [expandedIds, setExpandedIds] = useState<Set<string>>(() => loadPanelNavTreeExpandedIds());

  useEffect(() => {
    setExpandedIds((prev) => prunePanelNavTreeExpandedIds(prev, expandableIds));
  }, [expandableIds]);

  useEffect(() => {
    savePanelNavTreeExpandedIds(expandedIds);
  }, [expandedIds]);

  useEffect(() => {
    if (!activeFolderId) {
      return;
    }
    const ancestors = ancestorFolderIdsForNavTarget(layout.navEntries, activeFolderId);
    if (ancestors.length === 0) {
      return;
    }
    setExpandedIds((prev) => {
      let changed = false;
      const next = new Set(prev);
      for (const id of ancestors) {
        if (!next.has(id)) {
          next.add(id);
          changed = true;
        }
      }
      return changed ? next : prev;
    });
  }, [activeFolderId, layout.navEntries]);

  useEffect(() => {
    if (!isMultiRoot || !activePanelId) {
      return;
    }
    const root = layout.navEntries.find((e) => e.favorItemId === activePanelId);
    if (!root || (root.children ?? []).length === 0) {
      return;
    }
    setExpandedIds((prev) => {
      if (prev.has(activePanelId)) {
        return prev;
      }
      const next = new Set(prev);
      next.add(activePanelId);
      return next;
    });
  }, [activePanelId, isMultiRoot, layout.navEntries]);

  const onToggleExpand = useCallback((folderId: string) => {
    setExpandedIds((prev) => {
      const next = new Set(prev);
      if (next.has(folderId)) {
        next.delete(folderId);
      } else {
        next.add(folderId);
      }
      return next;
    });
  }, []);

  const onHomeClick = useCallback(() => {
    onNavigate(panelRootId, null);
  }, [onNavigate, panelRootId]);

  const homeHasChildren = layout.showPanelHomeNav && layout.navEntries.length > 0;
  const homeExpanded = expandedIds.has(panelRootId);

  useEffect(() => {
    if (!homeHasChildren) {
      return;
    }
    setExpandedIds((prev) => {
      if (prev.has(panelRootId)) {
        return prev;
      }
      const next = new Set(prev);
      next.add(panelRootId);
      return next;
    });
  }, [homeHasChildren, panelRootId]);

  const onHomeChevronToggle = useCallback(
    (ev: ReactMouseEvent<HTMLButtonElement>) => {
      ev.stopPropagation();
      onToggleExpand(panelRootId);
    },
    [onToggleExpand, panelRootId]
  );

  const removeNavFolder = useCallback(
    (folderId: string, folderTitle: string) => {
      if (deleteInFlightRef.current) return;
      deleteInFlightRef.current = true;
      void (async () => {
        try {
          const deleted = await withUnknownFavorOperation(async (owner) => {
            const confirmed = await confirmFolderDeleteById(folderId, folderTitle);
            if (!confirmed) return false;
            await owner.write(() => clipApi.deleteFavorite(folderId));
            return true;
          });
          if (!deleted) return;
          onNavStructureChanged?.();
        } catch (e) {
          setNavError(e instanceof Error ? e.message : String(e));
        } finally {
          deleteInFlightRef.current = false;
        }
      })();
    },
    [confirmFolderDeleteById, onNavStructureChanged]
  );

  const {
    target: renameTarget,
    title: renameTitle,
    setTitle: setRenameTitle,
    busy: renameBusy,
    open: openRenameDialog,
    close: closeRenameDialog,
    submit: submitRename
  } = useFavoriteTitleRenameSession(
    () => onNavStructureChanged?.(),
    (error) => setNavError(error instanceof Error ? error.message : String(error))
  );

  const openSidebarContextMenu = useCallback(
    (
      event: ReactMouseEvent<HTMLElement>,
      parentFolderId: string,
      folderTarget?: { id: string; title: string }
    ) => {
      event.preventDefault();
      event.stopPropagation();

      const dismiss = (): void => setContextMenu(null);
      const entries = buildPanelNavSidebarContextMenuEntries({
        close: dismiss,
        onAddFavoriteFolder: () => {
          shellMenu.openAddFolderDialog(parentFolderId);
        },
        onAddFavoriteFolderAtRoot: () => {
          shellMenu.openAddFolderDialog(PANEL_NAV_ROOT_FOLDER_ID);
        },
        onRename: folderTarget
          ? () => {
              openRenameDialog(folderTarget);
            }
          : undefined,
        onRemove: folderTarget
          ? () => {
              removeNavFolder(folderTarget.id, folderTarget.title);
            }
          : undefined
      });
      setContextMenu(openClipContextMenuAt(event, entries));
    },
    [openRenameDialog, removeNavFolder, shellMenu]
  );

  const openNavRowContextMenu = useCallback(
    (entry: PanelNavEntryDto, _isRootRow: boolean, event: ReactMouseEvent<HTMLElement>) => {
      openSidebarContextMenu(event, entry.favorItemId, {
        id: entry.favorItemId,
        title: entry.title
      });
    },
    [openSidebarContextMenu]
  );

  const openHomeRowContextMenu = useCallback(
    (event: ReactMouseEvent<HTMLElement>) => {
      openSidebarContextMenu(event, panelRootId, {
        id: panelRootId,
        title: layout.rootTitle
      });
    },
    [layout.rootTitle, openSidebarContextMenu, panelRootId]
  );

  const onDetachedOrphansClick = useCallback(() => {
    if (suppressNavClickRef.current) {
      return;
    }
    const panelId = activePanelId || panelRootId;
    if (!panelId) {
      return;
    }
    onNavigate(panelId, PANEL_DETACHED_ORPHANS_FOLDER_ID);
  }, [activePanelId, onNavigate, panelRootId]);

  const onSidebarContextMenu = useCallback(
    (event: ReactMouseEvent<HTMLElement>) => {
      const target = event.target as HTMLElement | null;
      if (target?.closest(".panel-nav-tree-row")) {
        return;
      }
      openSidebarContextMenu(event, addTargetFolderId);
    },
    [addTargetFolderId, openSidebarContextMenu]
  );

  const clearExpandHoverTimer = useCallback(() => {
    if (expandHoverTimerRef.current !== null) {
      window.clearTimeout(expandHoverTimerRef.current);
      expandHoverTimerRef.current = null;
    }
  }, []);

  const clearNavPointerDragState = useCallback(() => {
    clearExpandHoverTimer();
    pointerDragRef.current = null;
    setNavDropTarget(null);
    setDraggingNavId(null);
  }, [clearExpandHoverTimer]);

  const suppressNavClickAfterDrag = useCallback(() => {
    suppressNavClickRef.current = true;
    if (suppressNavClickTimerRef.current !== null) {
      window.clearTimeout(suppressNavClickTimerRef.current);
    }
    suppressNavClickTimerRef.current = window.setTimeout(() => {
      suppressNavClickRef.current = false;
      suppressNavClickTimerRef.current = null;
    }, 200);
  }, []);

  const applyNavDrop = useCallback(
    async (sourceId: string, target: PanelNavDropTarget) => {
      try {
        await withUnknownFavorOperation(async (owner) => {
          const optimistic = computePanelNavEntriesAfterDrop({
            entries: layout.navEntries,
            sourceId,
            target,
            showPanelHomeNav: layout.showPanelHomeNav,
            panelRootId
          });
          if (optimistic) {
            onOptimisticNavEntries?.(optimistic);
          }

          await applyPanelNavDrop({
            sourceId,
            target,
            entries: layout.navEntries,
            showPanelHomeNav: layout.showPanelHomeNav,
            panelRootId,
            reorderPanelChildren: (payload) =>
              owner.write(() => clipApi.reorderPanelChildren(payload)),
            movePanelChild: (payload) =>
              owner.write(() => clipApi.movePanelChild(payload))
          });
        });
      } catch (e) {
        onNavStructureChanged?.();
        setNavError(e instanceof Error ? e.message : String(e));
      }
    },
    [
      layout.navEntries,
      layout.showPanelHomeNav,
      onNavStructureChanged,
      onOptimisticNavEntries,
      panelRootId
    ]
  );

  const resolveNavRowAtPoint = useCallback(
    (clientX: number, clientY: number): { targetId: string; rowRect: DOMRect } | null => {
      const shell = sidebarRef.current;
      if (!shell) {
        return null;
      }

      const element = document.elementFromPoint(clientX, clientY) as HTMLElement | null;
      const row = element?.closest<HTMLElement>(".panel-nav-tree-row[data-nav-favor-id]");
      if (!row || !shell.contains(row)) {
        return null;
      }

      const targetId = row.dataset.navFavorId ?? "";
      if (!targetId) {
        return null;
      }

      return { targetId, rowRect: row.getBoundingClientRect() };
    },
    []
  );

  const scheduleExpandOnIntoHover = useCallback(
    (targetId: string, zone: PanelNavDropZone) => {
      if (zone !== "into" || !expandableIds.has(targetId)) {
        clearExpandHoverTimer();
        if (pointerDragRef.current) {
          pointerDragRef.current.expandHoverTargetId = null;
        }
        return;
      }

      const state = pointerDragRef.current;
      if (state?.expandHoverTargetId === targetId) {
        return;
      }

      clearExpandHoverTimer();
      if (state) {
        state.expandHoverTargetId = targetId;
      }

      expandHoverTimerRef.current = window.setTimeout(() => {
        expandHoverTimerRef.current = null;
        setExpandedIds((prev) => {
          if (prev.has(targetId)) {
            return prev;
          }
          const next = new Set(prev);
          next.add(targetId);
          return next;
        });
      }, 450);
    },
    [clearExpandHoverTimer, expandableIds]
  );

  const onNavPointerDown = useCallback(
    (favorItemId: string, ev: ReactPointerEvent<HTMLButtonElement>) => {
      if (ev.button !== 0 || !ev.isPrimary) {
        return;
      }

      pointerDragRef.current = {
        sourceId: favorItemId,
        pointerId: ev.pointerId,
        startX: ev.clientX,
        startY: ev.clientY,
        dragging: false,
        dropTarget: null,
        expandHoverTargetId: null
      };
      ev.currentTarget.setPointerCapture?.(ev.pointerId);
    },
    []
  );

  useEffect(() => {
    const startThreshold = 5;

    const onPointerMove = (ev: globalThis.PointerEvent): void => {
      const state = pointerDragRef.current;
      if (!state || ev.pointerId !== state.pointerId) {
        return;
      }

      const moved = Math.hypot(ev.clientX - state.startX, ev.clientY - state.startY);
      if (!state.dragging && moved < startThreshold) {
        return;
      }

      ev.preventDefault();
      if (!state.dragging) {
        state.dragging = true;
        setDraggingNavId(state.sourceId);
      }

      const hit = resolveNavRowAtPoint(ev.clientX, ev.clientY);
      let dropTarget: PanelNavDropTarget | null = null;
      if (hit) {
        const zone = resolvePanelNavDropZone(hit.rowRect, ev.clientY);
        if (isValidPanelNavDrop(layout.navEntries, state.sourceId, hit.targetId, zone)) {
          dropTarget = { targetId: hit.targetId, zone };
          scheduleExpandOnIntoHover(hit.targetId, zone);
        } else {
          clearExpandHoverTimer();
          if (state) {
            state.expandHoverTargetId = null;
          }
        }
      } else {
        clearExpandHoverTimer();
        if (state) {
          state.expandHoverTargetId = null;
        }
      }

      state.dropTarget = dropTarget;
      setNavDropTarget(dropTarget);
    };

    const onPointerUp = (ev: globalThis.PointerEvent): void => {
      const state = pointerDragRef.current;
      if (!state || ev.pointerId !== state.pointerId) {
        return;
      }

      const { dragging, sourceId, dropTarget } = state;
      clearNavPointerDragState();
      if (!dragging) {
        return;
      }

      ev.preventDefault();
      suppressNavClickAfterDrag();
      if (!dropTarget) {
        return;
      }

      void applyNavDrop(sourceId, dropTarget);
    };

    const onPointerCancel = (ev: globalThis.PointerEvent): void => {
      const state = pointerDragRef.current;
      if (!state || ev.pointerId !== state.pointerId) {
        return;
      }

      clearNavPointerDragState();
    };

    window.addEventListener("pointermove", onPointerMove, true);
    window.addEventListener("pointerup", onPointerUp, true);
    window.addEventListener("pointercancel", onPointerCancel, true);
    return () => {
      window.removeEventListener("pointermove", onPointerMove, true);
      window.removeEventListener("pointerup", onPointerUp, true);
      window.removeEventListener("pointercancel", onPointerCancel, true);
    };
  }, [
    applyNavDrop,
    clearExpandHoverTimer,
    clearNavPointerDragState,
    layout.navEntries,
    resolveNavRowAtPoint,
    scheduleExpandOnIntoHover,
    suppressNavClickAfterDrag
  ]);

  /** Keep the active tree row visible after selection or ancestor expand. */
  useEffect(() => {
    const root = sidebarRef.current;
    if (!root) {
      return;
    }

    const scrollActiveRowIntoView = (): void => {
      const row = root.querySelector<HTMLElement>(".panel-nav-tree-row.is-active");
      row?.scrollIntoView({ block: "nearest", inline: "nearest" });
    };

    requestAnimationFrame(() => {
      requestAnimationFrame(scrollActiveRowIntoView);
    });
  }, [activePanelId, activeFolderId, isPanelHomeActive, expandedIds]);

  const homeDropZone =
    navDropTarget?.targetId === panelRootId
      ? navDropTarget.zone
      : externalDropNavId === panelRootId
        ? "into"
        : null;

  return (
    <>
      <aside
        ref={sidebarRef}
        className="panel-overview-sidebar"
        aria-label="面板导航"
        style={{ width: navWidth, flexBasis: navWidth }}
        onContextMenu={onSidebarContextMenu}
      >
        {navError ? <div className="panel-overview-sidebar-error">{navError}</div> : null}
        <div className="panel-overview-sidebar-body">
          {layout.navEntries.length === 0 && !layout.showPanelHomeNav ? (
            <p className="panel-overview-sidebar-empty">暂无超级面板</p>
          ) : null}
          <ul
            className={`panel-nav-tree${draggingNavId || externalItemDragActive ? " panel-nav-tree--reordering" : ""}${externalItemDragActive ? " panel-nav-tree--external-drop" : ""}`}
            role="tree"
            aria-label="面板分区"
          >
          {layout.showPanelHomeNav ? (
            <li
              className="panel-nav-tree-node"
              role="treeitem"
              aria-expanded={homeHasChildren ? homeExpanded : undefined}
            >
              <div
                className={[
                  "panel-nav-tree-row",
                  isPanelHomeActive ? "is-active" : "",
                  homeDropZone === "before" ? "is-drop-before" : "",
                  homeDropZone === "after" ? "is-drop-after" : "",
                  homeDropZone === "into" ? "is-drop-into" : ""
                ]
                  .filter(Boolean)
                  .join(" ")}
                style={{ paddingLeft: "4px" }}
                data-nav-favor-id={panelRootId}
                onContextMenu={openHomeRowContextMenu}
              >
                <button type="button" className="panel-nav-tree-row-hit" onClick={onHomeClick}>
                  <span className="panel-nav-tree-icon" aria-hidden="true">
                    {layout.rootIcon ? (
                      <IconControl file={layout.rootIcon} kind="Favorites" size={16} />
                    ) : (
                      <ClipListItemFaIcon glyph={faLightFolder} className="panel-item-fa" />
                    )}
                  </span>
                  <span className="panel-nav-tree-label">{layout.rootTitle}</span>
                </button>
                {homeHasChildren ? (
                  <PanelNavChevron
                    expanded={homeExpanded}
                    onToggle={onHomeChevronToggle}
                    label={`${layout.rootTitle}，${homeExpanded ? "折叠" : "展开"}`}
                  />
                ) : null}
              </div>
              {homeHasChildren && homeExpanded ? (
                <ul className="panel-nav-tree-children" role="group">
                  {layout.navEntries.map((entry) => (
                    <PanelNavTreeNode
                      key={entry.favorItemId}
                      entry={entry}
                      panelRootId={panelRootId}
                      depth={1}
                      isMultiRoot={false}
                      activePanelId={activePanelId}
                      activeFolderId={activeFolderId}
                      expandedIds={expandedIds}
                      draggingNavId={draggingNavId}
                      navDropTarget={navDropTarget}
                      externalDropNavId={externalDropNavId}
                      suppressNavClickRef={suppressNavClickRef}
                      onToggleExpand={onToggleExpand}
                      onNavigate={onNavigate}
                      onNavRowContextMenu={openNavRowContextMenu}
                      onNavPointerDown={onNavPointerDown}
                    />
                  ))}
                </ul>
              ) : null}
            </li>
          ) : (
            <>
              {layout.navEntries.map((entry) => (
                <PanelNavTreeNode
                  key={entry.favorItemId}
                  entry={entry}
                  panelRootId={entry.favorItemId}
                  depth={0}
                  isMultiRoot={isMultiRoot}
                  activePanelId={activePanelId}
                  activeFolderId={activeFolderId}
                  expandedIds={expandedIds}
                  draggingNavId={draggingNavId}
                  navDropTarget={navDropTarget}
                  externalDropNavId={externalDropNavId}
                  suppressNavClickRef={suppressNavClickRef}
                  onToggleExpand={onToggleExpand}
                  onNavigate={onNavigate}
                  onNavRowContextMenu={openNavRowContextMenu}
                  onNavPointerDown={onNavPointerDown}
                />
              ))}
            </>
          )}
          </ul>
        </div>
        {draggingNavId ? (
          <p className="panel-nav-drop-hint" aria-live="polite">
            {panelNavDropZoneHint(navDropTarget?.zone ?? null)}
          </p>
        ) : null}
        {showDetachedOrphansNav ? (
          <section className="panel-overview-sidebar-footer" aria-label={PANEL_DETACHED_ORPHANS_TITLE}>
            <div
              className={
                isDetachedOrphansActive
                  ? "panel-nav-tree-row panel-overview-sidebar-footer-row is-active"
                  : "panel-nav-tree-row panel-overview-sidebar-footer-row"
              }
              style={{ paddingLeft: "4px" }}
            >
              <button
                type="button"
                className="panel-nav-tree-row-hit"
                onClick={onDetachedOrphansClick}
              >
                <span className="panel-nav-tree-icon" aria-hidden="true">
                  <ClipListItemFaIcon glyph={faLightFolder} className="panel-item-fa" />
                </span>
                <span className="panel-nav-tree-label">{PANEL_DETACHED_ORPHANS_TITLE}</span>
              </button>
            </div>
          </section>
        ) : null}
      </aside>

      <ClipContextMenuOverlay menu={contextMenu} onDismiss={() => setContextMenu(null)} menuRef={contextMenuRef} ariaLabel="面板导航" />

      <PanelFavoriteAddDialogs
        dialog={shellMenu.addDialog}
        addLoading={shellMenu.addLoading}
        addDialogError={shellMenu.addDialogError}
        addTextDraft={shellMenu.addTextDraft}
        addBatchDraft={shellMenu.addBatchDraft}
        addFolderTitle={shellMenu.addFolderTitle}
        onClose={shellMenu.closeAddDialog}
        onAddTextDraftChange={shellMenu.setAddTextDraft}
        onAddBatchDraftChange={shellMenu.setAddBatchDraft}
        onAddFolderTitleChange={shellMenu.setAddFolderTitle}
        onSubmitText={shellMenu.submitAddText}
        onSubmitBatch={shellMenu.submitAddBatch}
        onSubmitFolder={shellMenu.submitAddFolder}
      />

      {deleteConfirmDialog}

      <FavoriteTitleRenameDialog
        target={renameTarget}
        title={renameTitle}
        busy={renameBusy}
        heading="编辑"
        ariaLabel="编辑收藏夹名称"
        onTitleChange={setRenameTitle}
        onClose={closeRenameDialog}
        onSubmit={submitRename}
      />

    </>
  );
});
