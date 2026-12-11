import { useCallback, useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import { menuApi } from "../core/menuApi";
import { postSuperMenuContentPointer } from "../core/clipHostSuperMenu";
import { IconControl } from "./IconControl";
import {
  invokeSuperMenuDevNode,
  loadSuperMenuDevChildren,
  loadSuperMenuDevContextMenu
} from "./superMenuDevPreview";
import type {
  MenuInvokeMode,
  SuperMenuHostStyle,
  SuperMenuNode,
  SuperMenuNodePage,
  SuperMenuOpenColumn,
  SuperMenuSessionSnapshot,
  SuperMenuValueState
} from "./superMenuTypes";
import { USE_SUPER_MENU_MOCK } from "./superMenuTypes";

const COLUMN_GAP_PX = 4;
const EDGE_PAD_PX = 10;
const COLUMN_MIN_WIDTH = 200;
/** How far child columns move from top-of-row align toward centering on the parent row (0–1). */
const CHILD_COLUMN_CENTER_BLEND = 0.55;

type AnchorPoint = { x: number; y: number };

type SuperMenuTreeProps = {
  session: SuperMenuSessionSnapshot;
  anchor: AnchorPoint;
  onDismiss: () => void;
  onStatus?: (message: string) => void;
  onSessionPatch?: (next: SuperMenuSessionSnapshot) => void;
  /** Refresh full session (Root refresh scope). */
  onRefreshRoot?: () => void | Promise<void>;
  /**
   * overlay: cascading absolute columns (classic Super Menu).
   * flow: horizontal flex columns that fit the host container (Super Hub).
   */
  layout?: "overlay" | "flow";
  /** Hub file/favor: tighter rows; path shown via native title tooltip. */
  density?: "default" | "compact";
  /**
   * auto: classic Super Menu — prefer growing upward from the pointer.
   * below: root column top stays at anchor.y (e.g. when caller already clamped).
   */
  rootPlacement?: "auto" | "below";
  /**
   * Minimum top (viewport client Y) for columns — Super Hub passes category chip
   * bar bottom so upward growth / clamp never covers the chips.
   */
  rootMinTop?: number;
};

function iconKindForNode(node: SuperMenuNode): string | undefined {
  const role = (node.role || "").toLowerCase();
  if (role === "bookmark-folder") {
    return "Directory";
  }
  if (role === "bookmark") {
    return "Link";
  }
  return undefined;
}

function nodeEnabled(node: SuperMenuNode): boolean {
  return node.kind !== "Separator" && node.isEnabled !== false;
}

function canExpand(node: SuperMenuNode): boolean {
  return node.kind !== "Value" && Boolean(node.hasChildren || node.kind === "Folder");
}

function measureRowAnchors(rowEl: HTMLElement): { anchorTop: number; anchorMid: number } {
  const parentCol = rowEl.closest(".super-menu-column");
  if (!parentCol) {
    const top = rowEl.offsetTop;
    return { anchorTop: top, anchorMid: top + rowEl.offsetHeight / 2 };
  }
  const parentRect = parentCol.getBoundingClientRect();
  const rowRect = rowEl.getBoundingClientRect();
  const anchorTop = rowRect.top - parentRect.top;
  const anchorMid = rowRect.top + rowRect.height / 2 - parentRect.top;
  return { anchorTop, anchorMid };
}

function normalizeInvokeMode(mode: SuperMenuNode["invokeMode"] | number | null | undefined): MenuInvokeMode {
  if (mode === 1 || mode === "Invoke") {
    return "Invoke";
  }
  if (mode === 2 || mode === "InvokeAndExpand") {
    return "InvokeAndExpand";
  }
  if (typeof mode === "string") {
    const lower = mode.trim().toLowerCase();
    if (lower === "invoke") {
      return "Invoke";
    }
    if (lower === "invokeandexpand") {
      return "InvokeAndExpand";
    }
  }
  return "None";
}

/** File/folder rows usually put the path in description or payload. */
function looksLikeOpenablePath(node: SuperMenuNode): boolean {
  const path = (node.payload?.path || node.description || "").trim();
  if (!path) {
    return false;
  }
  return /^[a-zA-Z]:[\\/]/.test(path) || path.startsWith("\\\\") || path.startsWith("/");
}

function shouldPrimaryInvoke(node: SuperMenuNode): boolean {
  if (typeof node.invokeMode === "string" && node.invokeMode.trim().toLowerCase() === "expand") {
    return false;
  }
  const mode = normalizeInvokeMode(node.invokeMode);
  if (mode === "Invoke" || mode === "InvokeAndExpand") {
    return true;
  }
  // Leaf commands invoke; only old path-bearing containers with no mode use a fallback.
  if (!canExpand(node)) {
    return true;
  }
  return node.invokeMode == null && looksLikeOpenablePath(node);
}

function formatValuePercent(value: SuperMenuValueState): string {
  // Opacity-style ranges (0/26–255): show absolute percent of max, not of (max-min).
  if (value.max >= 200) {
    return `${Math.round((value.current / value.max) * 100)}%`;
  }
  const span = value.max - value.min;
  if (span <= 0) {
    return String(Math.round(value.current));
  }
  const pct = ((value.current - value.min) / span) * 100;
  return `${Math.round(pct)}%`;
}

function SuperMenuValueRow(props: {
  node: SuperMenuNode;
  style: SuperMenuHostStyle;
  disabled: boolean;
  onCommit: (node: SuperMenuNode, next: number) => void;
}): JSX.Element {
  const { node, style, disabled, onCommit } = props;
  const value = node.value ?? { min: 0, max: 100, step: 1, current: 0 };
  const [local, setLocal] = useState(value.current);
  const draggingRef = useRef(false);

  useEffect(() => {
    // Avoid clobbering in-drag local value when a late patchedItem arrives.
    if (!draggingRef.current) {
      setLocal(value.current);
    }
  }, [value.current, node.id]);

  const display = formatValuePercent({ ...value, current: local });

  const commit = (next: number): void => {
    onCommit(node, next);
  };

  return (
    <div
      className={["super-menu-value", disabled ? "is-disabled" : ""].filter(Boolean).join(" ")}
      role="group"
      aria-label={node.title || "数值"}
      onMouseDown={(e) => e.stopPropagation()}
      onPointerDown={(e) => e.stopPropagation()}
      onClick={(e) => e.stopPropagation()}
    >
      <span className="super-menu-value-title" style={{ fontSize: `${style.menuFontSize}px` }}>
        {node.title || "数值"}
      </span>
      <input
        className="super-menu-value-range"
        type="range"
        min={value.min}
        max={value.max}
        step={value.step && value.step > 0 ? value.step : 1}
        value={local}
        disabled={disabled}
        onPointerDown={(e) => {
          e.stopPropagation();
          draggingRef.current = true;
        }}
        onChange={(e) => {
          setLocal(Number(e.target.value));
        }}
        onPointerUp={(e) => {
          e.stopPropagation();
          draggingRef.current = false;
          commit(Number((e.target as HTMLInputElement).value));
        }}
        onPointerCancel={() => {
          draggingRef.current = false;
          commit(local);
        }}
        onBlur={() => {
          if (draggingRef.current) {
            draggingRef.current = false;
            commit(local);
          }
        }}
        onKeyUp={(e) => {
          if (e.key === "ArrowLeft" || e.key === "ArrowRight" || e.key === "Home" || e.key === "End") {
            commit(Number((e.target as HTMLInputElement).value));
          }
        }}
      />
      <span className="super-menu-value-readout" aria-hidden>
        {display}
      </span>
    </div>
  );
}


function clamp(n: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, n));
}

function patchRootItem(
  snapshot: SuperMenuSessionSnapshot,
  patched: SuperMenuNode
): SuperMenuSessionSnapshot {
  return {
    ...snapshot,
    root: {
      ...snapshot.root,
      items: snapshot.root.items.map((n) => (n.id === patched.id ? patched : n))
    }
  };
}

function SuperMenuColumnView(props: {
  column: SuperMenuOpenColumn;
  columnIndex: number;
  style: SuperMenuHostStyle;
  activePath: string[];
  left: number;
  top: number;
  maxHeight: number;
  flow?: boolean;
  compact?: boolean;
  onEnterItem: (columnIndex: number, node: SuperMenuNode, rowEl: HTMLElement) => void;
  onClickItem: (node: SuperMenuNode, keepOpen?: boolean) => void;
  onContextItem: (columnIndex: number, node: SuperMenuNode, rowEl: HTMLElement) => void;
  onSetValue: (node: SuperMenuNode, next: number) => void;
  onLoadMore: (columnIndex: number) => void;
}): JSX.Element {
  const {
    column,
    columnIndex,
    style,
    activePath,
    left,
    top,
    maxHeight,
    flow,
    compact,
    onEnterItem,
    onClickItem,
    onContextItem,
    onSetValue,
    onLoadMore
  } = props;
  const activeId = activePath[columnIndex] ?? "";

  const cssVars = {
    "--super-menu-font-size": `${style.menuFontSize}px`,
    "--super-menu-icon-size": `${style.iconSize}px`,
    "--super-menu-max-width": `${style.menuMaxWidth}px`
  } as CSSProperties;

  const tryLoadMoreNearEnd = useCallback(
    (el: HTMLDivElement): void => {
      if (!column.hasMore || column.loadingMore || column.loading) {
        return;
      }
      const remaining = el.scrollHeight - el.scrollTop - el.clientHeight;
      if (remaining <= 48) {
        onLoadMore(columnIndex);
      }
    },
    [column.hasMore, column.loading, column.loadingMore, columnIndex, onLoadMore]
  );

  return (
    <div
      className={[
        "super-menu-column",
        flow ? "super-menu-column--flow" : "",
        column.collection === "context-menu" ? "super-menu-column--context" : ""
      ]
        .filter(Boolean)
        .join(" ")}
      role="menu"
      style={{
        ...cssVars,
        ...(flow
          ? { maxHeight: `${maxHeight}px` }
          : {
              left: `${left}px`,
              top: `${top}px`,
              maxHeight: `${maxHeight}px`
            })
      }}
      data-column-index={columnIndex}
      onPointerDown={() => {
        // Opaque chrome still notifies host so WH_MOUSE_LL outside-dismiss skips this gesture.
        postSuperMenuContentPointer();
      }}
      onMouseDown={() => {
        postSuperMenuContentPointer();
      }}
      onScroll={(e) => {
        tryLoadMoreNearEnd(e.currentTarget);
      }}
      onWheel={(e) => {
        // Mirror WPF: downward wheel asks for the next batch (even when not at max scroll yet).
        if (e.deltaY > 0 && column.hasMore && !column.loadingMore && !column.loading) {
          onLoadMore(columnIndex);
        }
      }}
    >
      {column.loading ? (
        <div className="super-menu-column-status">加载中…</div>
      ) : column.items.length === 0 ? (
        <div className="super-menu-column-status">空</div>
      ) : (
        <>
          {column.items.map((node) => {
            if (node.kind === "Separator") {
              return <div key={node.id} className="super-menu-separator" role="separator" />;
            }
            if (node.kind === "Value") {
              return (
                <SuperMenuValueRow
                  key={node.id}
                  node={node}
                  style={style}
                  disabled={!nodeEnabled(node)}
                  onCommit={onSetValue}
                />
              );
            }
            const enabled = nodeEnabled(node);
            const isActive = activeId === node.id;
            const showChevron = canExpand(node);
            const opacity = node.visual?.opacity;
            const tip = [node.title, node.description].filter(Boolean).join(" — ");
            return (
              <button
                key={node.id}
                type="button"
                role="menuitem"
                className={[
                  "super-menu-item",
                  compact ? "super-menu-item--compact" : "",
                  isActive ? "is-active" : "",
                  !enabled ? "is-disabled" : "",
                  node.kind === "Check" && node.check?.isChecked ? "is-checked" : ""
                ]
                  .filter(Boolean)
                  .join(" ")}
                style={opacity != null ? { opacity } : undefined}
                disabled={!enabled && !node.hasContextMenu}
                aria-disabled={!enabled || undefined}
                title={tip}
                aria-haspopup={showChevron || node.hasContextMenu ? "menu" : undefined}
                aria-expanded={showChevron && isActive ? true : undefined}
                onMouseEnter={(e) => {
                  if (!enabled) {
                    return;
                  }
                  onEnterItem(columnIndex, node, e.currentTarget);
                }}
                onContextMenu={(e) => {
                  e.preventDefault();
                  e.stopPropagation();
                  if (!node.hasContextMenu) {
                    return;
                  }
                  onContextItem(columnIndex, node, e.currentTarget);
                }}
                onClick={(e) => {
                  e.stopPropagation();
                  if (!enabled || e.detail > 1) {
                    return;
                  }
                  // Hover already expands; primary click should open when the host
                  // marks Invoke / InvokeAndExpand, or when the row carries a path.
                  if (shouldPrimaryInvoke(node)) {
                    onClickItem(node, e.ctrlKey);
                    return;
                  }
                  if (showChevron) {
                    onEnterItem(columnIndex, node, e.currentTarget);
                  }
                }}
                onDoubleClick={(e) => {
                  e.stopPropagation();
                  e.preventDefault();
                  // The first click already executed or expanded this row.
                }}
              >
                <span className="super-menu-item-leading">
                  {node.kind === "Check" ? (
                    <span className="super-menu-check" aria-hidden>
                      {node.check?.isChecked ? "✓" : ""}
                    </span>
                  ) : (
                    <span className="super-menu-icon">
                      <IconControl file={node.icon} kind={iconKindForNode(node)} size={style.iconSize} />
                    </span>
                  )}
                </span>
                <span className="super-menu-item-body">
                  <span className="super-menu-item-title">{node.title}</span>
                  {!compact && node.description ? (
                    <span className="super-menu-item-desc">{node.description}</span>
                  ) : null}
                </span>
                {showChevron ? (
                  <span className="super-menu-item-chevron" aria-hidden
                    onClick={(e) => {
                      e.stopPropagation();
                      if (!enabled || e.detail > 1) return;
                      const row = e.currentTarget.closest<HTMLButtonElement>("button");
                      if (row) onEnterItem(columnIndex, node, row);
                    }}>
                    ›
                  </span>
                ) : node.hasContextMenu ? (
                  <span className="super-menu-item-chevron super-menu-item-chevron--ctx" aria-hidden
                    onClick={(e) => {
                      e.stopPropagation();
                      if (e.detail > 1) return;
                      const row = e.currentTarget.closest<HTMLButtonElement>("button");
                      if (row) onContextItem(columnIndex, node, row);
                    }}>
                    ⋮
                  </span>
                ) : null}
              </button>
            );
          })}
          {column.hasMore ? (
            <div className="super-menu-column-status super-menu-column-more" aria-live="polite">
              {column.loadingMore ? "加载更多…" : "向下滚动加载更多"}
            </div>
          ) : null}
        </>
      )}
    </div>
  );
}

export function SuperMenuTree(props: SuperMenuTreeProps): JSX.Element {
  const {
    session,
    anchor,
    onDismiss,
    onStatus,
    onSessionPatch,
    onRefreshRoot,
    layout = "overlay",
    density = "default",
    rootPlacement = "auto",
    rootMinTop
  } = props;
  const columnFloorY = Math.max(EDGE_PAD_PX, rootMinTop ?? EDGE_PAD_PX);
  const flow = layout === "flow";
  const compact = density === "compact";
  const shellRef = useRef<HTMLDivElement>(null);
  const [columns, setColumns] = useState<SuperMenuOpenColumn[]>(() => [
    {
      parentId: "",
      collection: "children",
      anchorTop: 0,
      items: session.root.items
    }
  ]);
  const [activePath, setActivePath] = useState<string[]>([]);
  const [positions, setPositions] = useState<{ left: number; top: number }[]>([
    { left: anchor.x, top: anchor.y }
  ]);
  const [flowMaxHeight, setFlowMaxHeight] = useState(420);
  const [shellHeight, setShellHeight] = useState(600);
  const loadGenRef = useRef(0);
  const sessionLifetimeRef = useRef({ sessionId: session.sessionId, mounted: true });
  if (sessionLifetimeRef.current.sessionId !== session.sessionId) {
    sessionLifetimeRef.current = { sessionId: session.sessionId, mounted: true };
    loadGenRef.current++;
  }
  const sessionLifetime = sessionLifetimeRef.current;
  const isCurrentSession = useCallback(
    () => sessionLifetime.mounted && sessionLifetimeRef.current === sessionLifetime,
    [sessionLifetime]
  );

  useLayoutEffect(() => {
    sessionLifetime.mounted = true;
    return () => { sessionLifetime.mounted = false; };
  }, [sessionLifetime]);

  // Rebuild stack only on new session — keep open columns when only the anchor moves.
  useEffect(() => {
    setColumns([
      {
        parentId: "",
        collection: "children",
        anchorTop: 0,
        items: session.root.items
      }
    ]);
    setActivePath([]);
    setPositions([{ left: anchor.x, top: anchor.y }]);
  }, [session.sessionId]);

  // Keep root column items in sync without collapsing open child columns.
  useEffect(() => {
    setColumns((prev) => {
      if (prev.length === 0) {
        return [
          {
            parentId: "",
            collection: "children",
            anchorTop: 0,
            items: session.root.items
          }
        ];
      }
      const root = prev[0];
      if (root.parentId !== "" || root.collection !== "children") {
        return prev;
      }
      if (root.items === session.root.items) {
        return prev;
      }
      return [{ ...root, items: session.root.items }, ...prev.slice(1)];
    });
  }, [session.root.items]);

  useLayoutEffect(() => {
    if (flow) {
      return;
    }
    const shell = shellRef.current;
    if (!shell) {
      return;
    }
    const syncShellHeight = (): void => {
      setShellHeight(Math.max(160, window.innerHeight - EDGE_PAD_PX * 2));
    };
    syncShellHeight();
    const ro = typeof ResizeObserver !== "undefined" ? new ResizeObserver(syncShellHeight) : null;
    ro?.observe(shell);
    window.addEventListener("resize", syncShellHeight);
    return () => {
      ro?.disconnect();
      window.removeEventListener("resize", syncShellHeight);
    };
  }, [flow, columns.length]);

  useLayoutEffect(() => {
    if (flow) {
      return;
    }
    const shell = shellRef.current;
    if (!shell) {
      return;
    }
    // Viewport metrics: columns are position:fixed next to the pointer.
    const viewW = window.innerWidth;
    const viewH = window.innerHeight;
    const els = shell.querySelectorAll<HTMLElement>(".super-menu-column");
    if (els.length === 0) {
      return;
    }

    const next: { left: number; top: number }[] = [];
    // Sticky cascade direction: once we open leftward, keep growing that way
    // (a→b, c←b, d←c) instead of zigzag (a→b, c←b, c→d).
    let hDir: "right" | "left" = "right";

    els.forEach((el, i) => {
      const col = columns[i];
      const height = el.offsetHeight;
      const width = el.offsetWidth || COLUMN_MIN_WIDTH;
      let top: number;
      if (i === 0) {
        if (rootPlacement === "below") {
          // Keep root top at (or below) the caller-supplied anchor; never above floor.
          top = Math.max(columnFloorY, anchor.y);
        } else {
          // Prefer bottom-left at cursor (menu grows up + right). Floor keeps chips clear.
          const aboveTop = anchor.y - height;
          if (aboveTop >= columnFloorY) {
            top = aboveTop;
          } else {
            top = clamp(
              anchor.y,
              columnFloorY,
              Math.max(columnFloorY, viewH - height - EDGE_PAD_PX)
            );
          }
        }
      } else {
        const parentTop = next[i - 1]?.top ?? 0;
        const rowTop = parentTop + (col?.anchorTop ?? 0);
        let preferred = rowTop;
        if (typeof col?.anchorMid === "number") {
          const centerAligned = parentTop + col.anchorMid - height / 2;
          preferred =
            rowTop + (centerAligned - rowTop) * CHILD_COLUMN_CENTER_BLEND;
        }
        const floor =
          rootPlacement === "below" ? Math.max(columnFloorY, anchor.y) : columnFloorY;
        const ceiling = Math.max(floor, viewH - height - EDGE_PAD_PX);
        top = clamp(preferred, floor, ceiling);
      }

      let left: number;
      if (i === 0) {
        left = clamp(
          anchor.x,
          EDGE_PAD_PX,
          Math.max(EDGE_PAD_PX, viewW - width - EDGE_PAD_PX)
        );
        // Default cascade direction is right; open leftward only when the right
        // side cannot fit another typical column.
        const spaceRight = viewW - EDGE_PAD_PX - (left + width);
        hDir = spaceRight >= COLUMN_MIN_WIDTH + COLUMN_GAP_PX ? "right" : "left";
      } else {
        const prev = next[i - 1]!;
        const prevWidth = els[i - 1]?.offsetWidth || COLUMN_MIN_WIDTH;
        const placeRight = prev.left + prevWidth + COLUMN_GAP_PX;
        const placeLeft = prev.left - width - COLUMN_GAP_PX;
        const fitsRight = placeRight + width <= viewW - EDGE_PAD_PX;
        const fitsLeft = placeLeft >= EDGE_PAD_PX;

        if (hDir === "right") {
          if (fitsRight) {
            left = placeRight;
          } else if (fitsLeft) {
            left = placeLeft;
            hDir = "left";
          } else {
            // Neither side fits fully — bias toward the roomier side and clamp.
            const roomRight = Math.max(0, viewW - EDGE_PAD_PX - placeRight);
            const roomLeft = Math.max(0, prev.left - EDGE_PAD_PX);
            if (roomLeft > roomRight) {
              left = EDGE_PAD_PX;
              hDir = "left";
            } else {
              left = Math.max(EDGE_PAD_PX, viewW - EDGE_PAD_PX - width);
              hDir = "right";
            }
          }
        } else if (fitsLeft) {
          left = placeLeft;
        } else if (fitsRight) {
          left = placeRight;
          hDir = "right";
        } else {
          const roomRight = Math.max(0, viewW - EDGE_PAD_PX - placeRight);
          const roomLeft = Math.max(0, prev.left - EDGE_PAD_PX);
          if (roomRight > roomLeft) {
            left = Math.max(EDGE_PAD_PX, viewW - EDGE_PAD_PX - width);
            hDir = "right";
          } else {
            left = EDGE_PAD_PX;
            hDir = "left";
          }
        }
      }

      next.push({ left, top });
    });

    const changed =
      next.length !== positions.length ||
      next.some((p, i) => p.left !== positions[i]?.left || p.top !== positions[i]?.top);
    if (changed) {
      setPositions(next);
    }
  }, [columns, activePath, anchor.x, anchor.y, positions, session.style, flow, rootPlacement, columnFloorY]);

  useLayoutEffect(() => {
    if (!flow) {
      return;
    }
    const shell = shellRef.current;
    if (!shell) {
      return;
    }
    const sync = (): void => {
      const next = Math.max(160, shell.clientHeight - 4);
      setFlowMaxHeight((prev) => (prev === next ? prev : next));
    };
    sync();
    const ro = typeof ResizeObserver !== "undefined" ? new ResizeObserver(sync) : null;
    ro?.observe(shell);
    return () => ro?.disconnect();
  }, [flow, columns.length]);

  const loadChildrenPage = useCallback(
    async (
      nodeId: string,
      cursor?: string | null
    ): Promise<SuperMenuNodePage> => {
      if (USE_SUPER_MENU_MOCK) {
        const items = await loadSuperMenuDevChildren(nodeId);
        return { items, status: "Ready", hasMore: false };
      }
      const page = await menuApi.getChildren(session.sessionId, nodeId, {
        cursor: cursor || undefined
      });
      if (page.status === "Error") {
        throw new Error(page.message || "Failed to load children");
      }
      return page;
    },
    [session.sessionId]
  );

  const loadContext = useCallback(
    async (nodeId: string): Promise<SuperMenuNode[]> => {
      if (USE_SUPER_MENU_MOCK) {
        return loadSuperMenuDevContextMenu(nodeId);
      }
      const page = await menuApi.getContextMenu(session.sessionId, nodeId);
      if (page.status === "Error") {
        throw new Error(page.message || "Failed to load context menu");
      }
      return page.items ?? [];
    },
    [session.sessionId]
  );

  const openChildColumn = useCallback(
    async (columnIndex: number, node: SuperMenuNode, rowEl: HTMLElement) => {
      if (!isCurrentSession()) {
        return;
      }
      if (!canExpand(node)) {
        // Hovering a leaf also abandons a pending context/child column.
        loadGenRef.current++;
        setActivePath((prev) => prev.slice(0, columnIndex).concat(node.id));
        setColumns((prev) => prev.slice(0, columnIndex + 1));
        return;
      }

      const alreadyOpen =
        columns[columnIndex + 1]?.parentId === node.id &&
        columns[columnIndex + 1]?.collection === "children";
      setActivePath((prev) => {
        if (prev[columnIndex] === node.id) {
          return prev;
        }
        return prev.slice(0, columnIndex).concat(node.id);
      });
      if (alreadyOpen) {
        return;
      }

      const { anchorTop, anchorMid } = measureRowAnchors(rowEl);
      const gen = ++loadGenRef.current;
      setColumns((prev) => [
        ...prev.slice(0, columnIndex + 1),
        {
          parentId: node.id,
          collection: "children",
          anchorTop,
          anchorMid,
          items: [],
          loading: true
        }
      ]);

      try {
        const page = await loadChildrenPage(node.id);
        if (!isCurrentSession() || loadGenRef.current !== gen) {
          return;
        }
        setColumns((prev) => {
          const base = prev.slice(0, columnIndex + 1);
          const last = prev[columnIndex + 1];
          if (!last || last.parentId !== node.id || last.collection !== "children") {
            return prev;
          }
          return [
            ...base,
            {
              parentId: node.id,
              collection: "children",
              anchorTop,
              anchorMid,
              items: page.items ?? [],
              loading: false,
              hasMore: Boolean(page.hasMore),
              nextCursor: page.nextCursor ?? null,
              loadingMore: false
            }
          ];
        });
      } catch (err) {
        if (!isCurrentSession() || loadGenRef.current !== gen) {
          return;
        }
        onStatus?.((err as Error).message || "加载子项失败");
        setColumns((prev) => prev.slice(0, columnIndex + 1));
      }
    },
    [columns, isCurrentSession, loadChildrenPage, onStatus]
  );

  const loadMoreChildren = useCallback(
    async (columnIndex: number): Promise<void> => {
      if (!isCurrentSession()) {
        return;
      }
      const col = columns[columnIndex];
      if (
        !col ||
        col.collection !== "children" ||
        !col.parentId ||
        !col.hasMore ||
        col.loading ||
        col.loadingMore
      ) {
        return;
      }

      const parentId = col.parentId;
      const cursor = col.nextCursor || "more";
      const gen = ++loadGenRef.current;
      setColumns((prev) =>
        prev.map((c, i) => (i === columnIndex ? { ...c, loadingMore: true } : c))
      );

      try {
        const page = await loadChildrenPage(parentId, cursor);
        if (!isCurrentSession()) {
          return;
        }
        if (loadGenRef.current !== gen) {
          setColumns((prev) =>
            prev.map((c, i) =>
              i === columnIndex && c.parentId === parentId ? { ...c, loadingMore: false } : c
            )
          );
          return;
        }
        setColumns((prev) => {
          const cur = prev[columnIndex];
          if (!cur || cur.parentId !== parentId || cur.collection !== "children") {
            return prev;
          }
          const incoming = page.items ?? [];
          return prev.map((c, i) =>
            i === columnIndex
              ? {
                  ...c,
                  items: [...c.items, ...incoming],
                  hasMore: Boolean(page.hasMore),
                  nextCursor: page.nextCursor ?? null,
                  loadingMore: false
                }
              : c
          );
        });
      } catch (err) {
        if (!isCurrentSession()) {
          return;
        }
        setColumns((prev) =>
          prev.map((c, i) =>
            i === columnIndex && c.parentId === parentId ? { ...c, loadingMore: false } : c
          )
        );
        if (loadGenRef.current !== gen) {
          return;
        }
        onStatus?.((err as Error).message || "加载更多失败");
      }
    },
    [columns, isCurrentSession, loadChildrenPage, onStatus]
  );

  const openContextColumn = useCallback(
    async (columnIndex: number, node: SuperMenuNode, rowEl: HTMLElement) => {
      if (!isCurrentSession() || !node.hasContextMenu) {
        return;
      }

      const alreadyOpen =
        columns[columnIndex + 1]?.parentId === node.id &&
        columns[columnIndex + 1]?.collection === "context-menu";
      setActivePath((prev) => prev.slice(0, columnIndex).concat(node.id));
      if (alreadyOpen) {
        return;
      }

      const { anchorTop, anchorMid } = measureRowAnchors(rowEl);
      const gen = ++loadGenRef.current;
      setColumns((prev) => [
        ...prev.slice(0, columnIndex + 1),
        {
          parentId: node.id,
          collection: "context-menu",
          anchorTop,
          anchorMid,
          items: [],
          loading: true
        }
      ]);

      try {
        const kids = await loadContext(node.id);
        if (!isCurrentSession() || loadGenRef.current !== gen) {
          return;
        }
        setColumns((prev) => {
          const base = prev.slice(0, columnIndex + 1);
          return [
            ...base,
            {
              parentId: node.id,
              collection: "context-menu",
              anchorTop,
              anchorMid,
              items: kids,
              loading: false
            }
          ];
        });
        onStatus?.(kids.length ? "右键菜单已打开" : "无右键菜单项");
      } catch (err) {
        if (!isCurrentSession() || loadGenRef.current !== gen) {
          return;
        }
        onStatus?.((err as Error).message || "加载右键菜单失败");
        setColumns((prev) => prev.slice(0, columnIndex + 1));
      }
    },
    [columns, isCurrentSession, loadContext, onStatus]
  );

  const applyPatchedItem = useCallback(
    (patched: SuperMenuNode) => {
      if (!isCurrentSession()) {
        return;
      }
      setColumns((prev) =>
        prev.map((col) => ({
          ...col,
          items: col.items.map((n) => (n.id === patched.id ? patched : n))
        }))
      );
      // Only bubble session root patches; nested Value/Check patches stay in columns.
      if (session.root.items.some((n) => n.id === patched.id)) {
        onSessionPatch?.(patchRootItem(session, patched));
      }
    },
    [isCurrentSession, onSessionPatch, session]
  );

  const onSetValue = useCallback(
    async (node: SuperMenuNode, next: number) => {
      if (!isCurrentSession()) {
        return;
      }
      if (USE_SUPER_MENU_MOCK) {
        const patched: SuperMenuNode = {
          ...node,
          value: node.value
            ? { ...node.value, current: next }
            : { min: 0, max: 100, step: 1, current: next }
        };
        applyPatchedItem(patched);
        onStatus?.(`${node.title}: ${Math.round(next)}`);
        return;
      }

      try {
        const result = await menuApi.setValue(session.sessionId, node.id, { value: next });
        if (!isCurrentSession()) {
          return;
        }
        if (result.message) {
          onStatus?.(result.message);
        }
        if (result.patchedItem) {
          applyPatchedItem(result.patchedItem);
        }
      } catch (err) {
        if (isCurrentSession()) {
          onStatus?.((err as Error).message || "设置数值失败");
        }
      }
    },
    [applyPatchedItem, isCurrentSession, onStatus, session.sessionId]
  );

  const onClickItem = useCallback(
    async (node: SuperMenuNode, keepOpen = false) => {
      if (!isCurrentSession() || node.kind === "Value") {
        return;
      }

      if (USE_SUPER_MENU_MOCK) {
        const result = invokeSuperMenuDevNode(node);
        onStatus?.(result.message);
        if (result.patchedItem) {
          applyPatchedItem(result.patchedItem);
        }
        if (result.closeMenu && !keepOpen) {
          onDismiss();
        }
        return;
      }

      try {
        const result = await menuApi.invoke(session.sessionId, node.id);
        if (!isCurrentSession()) {
          return;
        }
        if (result.message) {
          onStatus?.(result.message);
        } else {
          onStatus?.(`已打开：${node.title}`);
        }
        if (result.patchedItem) {
          applyPatchedItem(result.patchedItem);
        }
        if (result.refresh === "Root" || result.refresh === "Session") {
          await onRefreshRoot?.();
        }
        // Ctrl belongs to the accepted click, even if released before the reply.
        if (isCurrentSession() && result.closeMenu !== false && !keepOpen) {
          onDismiss();
        }
      } catch (err) {
        if (isCurrentSession()) {
          onStatus?.((err as Error).message || "执行失败");
        }
      }
    },
    [applyPatchedItem, isCurrentSession, onDismiss, onRefreshRoot, onStatus, session.sessionId]
  );

  useEffect(() => {
    const onKey = (e: KeyboardEvent): void => {
      if (e.key === "Escape") {
        e.preventDefault();
        onDismiss();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onDismiss]);

  const columnMaxHeight = flow
    ? flowMaxHeight
    : rootPlacement === "below"
      ? Math.min(
          shellHeight,
          Math.max(120, window.innerHeight - Math.max(columnFloorY, anchor.y) - EDGE_PAD_PX)
        )
      : Math.min(
          shellHeight,
          Math.max(120, window.innerHeight - columnFloorY - EDGE_PAD_PX)
        );

  return (
    <div
      ref={shellRef}
      className={[
        "super-menu-tree",
        flow ? "super-menu-tree--flow" : "",
        compact ? "super-menu-tree--compact" : ""
      ]
        .filter(Boolean)
        .join(" ")}
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) {
          onDismiss();
        }
      }}
    >
      {columns.map((column, i) => (
        <SuperMenuColumnView
          key={`${column.collection}-${column.parentId || "root"}-${i}`}
          column={column}
          columnIndex={i}
          style={session.style}
          activePath={activePath}
          left={positions[i]?.left ?? anchor.x}
          top={positions[i]?.top ?? anchor.y}
          maxHeight={columnMaxHeight}
          flow={flow}
          compact={compact}
          onEnterItem={(ci, node, row) => {
            void openChildColumn(ci, node, row);
          }}
          onClickItem={(node, keepOpen) => {
            void onClickItem(node, keepOpen);
          }}
          onContextItem={(ci, node, row) => {
            void openContextColumn(ci, node, row);
          }}
          onSetValue={(node, next) => {
            void onSetValue(node, next);
          }}
          onLoadMore={(ci) => {
            void loadMoreChildren(ci);
          }}
        />
      ))}
    </div>
  );
}
