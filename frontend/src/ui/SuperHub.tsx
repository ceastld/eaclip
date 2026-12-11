import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type WheelEvent } from "react";
import {
  anchorPctToClientPoint,
  clientPointToAnchorPct,
  resolveOverlayViewportSize,
  type MenuAnchorPct
} from "../core/clipHostSuperMenu";
import { menuApi } from "../core/menuApi";
import { IconControl } from "./IconControl";
import { SuperHubClipboardPanel } from "./SuperHubClipboardPanel";
import { SuperHubFileCustomDirsPanel } from "./SuperHubFileCustomDirsPanel";
import { SuperMenuTree } from "./SuperMenuTree";
import type { SuperMenuNode, SuperMenuSessionSnapshot } from "./superMenuTypes";
import { USE_SUPER_MENU_MOCK } from "./superMenuTypes";
import { buildSuperMenuDevPreviewSession } from "./superMenuDevPreview";

export type SuperHubCategoryId = "window" | "file" | "favor" | "bookmarks" | "text" | "clipboard";

type SuperHubCategory = {
  id: SuperHubCategoryId;
  label: string;
  icon: string;
  /** menu session action; null = placeholder panel (e.g. clipboard) */
  menuAction: string | null;
  usesTree: boolean;
};

const CATEGORIES: SuperHubCategory[] = [
  { id: "window", label: "窗口", icon: "fa:Light_WindowRestore", menuAction: "window", usesTree: false },
  { id: "file", label: "文件", icon: "fa:Light_FolderOpen", menuAction: "file", usesTree: true },
  { id: "favor", label: "收藏", icon: "fa:Light_Star", menuAction: "favor", usesTree: true },
  {
    id: "bookmarks",
    label: "书签",
    icon: "fa:Light_Bookmark",
    menuAction: "bookmarks",
    usesTree: true
  },
  { id: "text", label: "文本", icon: "fa:Light_Font", menuAction: "text", usesTree: true },
  { id: "clipboard", label: "剪贴板", icon: "fa:Light_Clipboard", menuAction: null, usesTree: false }
];

const ARC_MAX_RADIUS = 3;

type WindowQuickKind = "topmost" | "minimize" | "maximize" | "close" | "kill" | "opacity" | "other";

/** Circular arc slots around selected; each window appears at most once. */
function buildArcSlots(
  count: number,
  selectedIndex: number,
  maxRadius = ARC_MAX_RADIUS
): { index: number; offset: number }[] {
  if (count <= 0) {
    return [];
  }
  const sel = ((selectedIndex % count) + count) % count;
  // Cap visible count to unique windows so left/right cannot show the same item.
  const maxShow = Math.min(count, 2 * maxRadius + 1);
  const left = Math.floor((maxShow - 1) / 2);
  const right = maxShow - 1 - left;
  const slots: { index: number; offset: number }[] = [];
  for (let offset = -left; offset <= right; offset++) {
    const index = (sel + offset + count * 8) % count;
    slots.push({ index, offset });
  }
  return slots;
}

function classifyAction(node: SuperMenuNode): WindowQuickKind {
  const t = (node.title || "").replace(/\s+/g, "");
  if (t.includes("置顶")) return "topmost";
  if (t.includes("最小化")) return "minimize";
  if (t.includes("最大化")) return "maximize";
  if (t.includes("关闭窗口") || t === "关闭") return "close";
  if (t.includes("结束进程")) return "kill";
  if (node.kind === "Value" || t.includes("不透明") || t.includes("透明")) return "opacity";
  return "other";
}

function actionButtonLabel(node: SuperMenuNode): string {
  const kind = classifyAction(node);
  if (node.kind === "Check") {
    const on = Boolean(node.check?.isChecked);
    if (kind === "topmost") {
      return on ? "取消置顶" : "置顶";
    }
    if (kind === "minimize") {
      return on ? "还原" : "最小化";
    }
    if (kind === "maximize") {
      return on ? "还原" : "最大化";
    }
  }
  return node.title;
}

/** Compact caption-bar labels for mini-window chrome. */
function chromeButtonLabel(node: SuperMenuNode, kind: WindowQuickKind): string {
  if (node.kind === "Check" && node.check?.isChecked) {
    if (kind === "minimize" || kind === "maximize") {
      return "还原";
    }
  }
  if (kind === "minimize") return "─";
  if (kind === "maximize") return "□";
  if (kind === "close") return "×";
  if (kind === "kill") return "结束";
  return actionButtonLabel(node);
}

/** Real window-switcher items only — do not treat generic Folder/Command as windows. */
function isWindowNode(node: SuperMenuNode): boolean {
  return node.role === "window" || Boolean(node.payload?.windowHandle);
}

function isSettingNode(node: SuperMenuNode): boolean {
  if (node.role === "setting") {
    return true;
  }
  const t = (node.title || "").replace(/\s+/g, "");
  return t.includes("设置");
}

const MENU_VERB_BY_INDEX = ["window", "text", "bookmarks", "file", "favor", "super", "reopen"] as const;

/** Coerce host action (string name, numeric enum, or mixed case) to a verb id. */
function normalizeMenuAction(action?: string | number | null): string {
  if (typeof action === "number" && action >= 0 && action < MENU_VERB_BY_INDEX.length) {
    return MENU_VERB_BY_INDEX[action];
  }
  if (typeof action === "string") {
    const trimmed = action.trim();
    if (!trimmed) {
      return "";
    }
    if (/^\d+$/.test(trimmed)) {
      return normalizeMenuAction(Number(trimmed));
    }
    return trimmed.toLowerCase();
  }
  return "";
}

/** When action is missing/wrong, detect file menu roots (recent files / opened folders / drives). */
function inferCategoryFromRoot(items?: SuperMenuNode[]): SuperHubCategoryId | null {
  if (!items?.length) {
    return null;
  }
  for (const n of items) {
    const role = (n.role || "").toLowerCase();
    if (role === "recent-files" || role === "file" || role === "opened-folder") {
      return "file";
    }
    if (role === "favor") {
      return "favor";
    }
    if (role === "bookmark" || role === "bookmarks" || role === "bookmark-folder") {
      return "bookmarks";
    }
    if (role === "text") {
      return "text";
    }
    const title = (n.title || "").replace(/\s+/g, "");
    if (
      title.includes("打开的文件夹") ||
      title.includes("最近使用的文件") ||
      title === "此电脑"
    ) {
      return "file";
    }
    if (title === "文本替换" || title.includes("文本操作") || title.includes("文本处理")) {
      return "text";
    }
    // Drive roots usually carry a filesystem path without a window handle.
    if (n.payload?.path && !n.payload?.windowHandle && (role === "" || role === "file")) {
      return "file";
    }
  }
  return null;
}

function collapseSeparators(items: SuperMenuNode[]): SuperMenuNode[] {
  const out: SuperMenuNode[] = [];
  for (const n of items) {
    if (n.kind === "Separator" && (out.length === 0 || out[out.length - 1]?.kind === "Separator")) {
      continue;
    }
    out.push(n);
  }
  while (out.length > 0 && out[out.length - 1]?.kind === "Separator") {
    out.pop();
  }
  return out;
}

function WindowCardPreview(props: {
  node: SuperMenuNode;
  selected: boolean;
}): JSX.Element {
  const { node, selected } = props;
  const hwnd = node.payload?.windowHandle;
  const [failed, setFailed] = useState(false);
  const src =
    !failed && typeof hwnd === "number" && hwnd > 0
      ? menuApi.windowThumbnailUrl(hwnd, selected ? 420 : 320)
      : null;

  useEffect(() => {
    setFailed(false);
  }, [hwnd, node.id]);

  if (src) {
    return (
      <img
        className="super-hub-card-thumb"
        src={src}
        alt=""
        draggable={false}
        onError={() => setFailed(true)}
      />
    );
  }

  return (
    <div className="super-hub-card-icon-fallback">
      <IconControl file={node.icon} size={56} />
    </div>
  );
}

type SuperHubProps = {
  /** Host-pushed session (often favor/super); hub may replace per-category. */
  seedSession: SuperMenuSessionSnapshot | null;
  /** Cursor anchor in viewport client coords (for position:fixed menu columns). */
  hostMenuAnchor?: { x: number; y: number } | null;
  onDismiss: () => void;
  onStatus?: (message: string) => void;
};

type HubSessionOwner = {
  category: SuperHubCategoryId;
  lifetime: number;
  request: number;
  sessionId: string;
};

const MENU_ANCHOR_NUDGE = { x: 0, y: 0 };
/** Clearance between category chip bar bottom and cascading menu top. */
const CATEGORY_MENU_GAP_PX = 10;
const ANCHOR_EDGE_PAD_PX = 10;

function defaultMenuAnchorClient(): { x: number; y: number } {
  const vp = resolveOverlayViewportSize();
  return {
    x: Math.round(vp.left + vp.width * 0.5),
    y: Math.round(vp.top + vp.height * 0.55)
  };
}

function readCategoryChipFloorY(hub: HTMLElement | null): number {
  if (!hub) {
    return ANCHOR_EDGE_PAD_PX;
  }
  const nav = hub.querySelector<HTMLElement>(".super-hub-categories");
  if (!nav) {
    return ANCHOR_EDGE_PAD_PX;
  }
  return Math.round(nav.getBoundingClientRect().bottom + CATEGORY_MENU_GAP_PX);
}

/** Keep menu near the pointer while never covering the category chip bar. */
function clampMenuAnchorNearPointer(
  point: { x: number; y: number },
  hub: HTMLElement | null
): { x: number; y: number } {
  const vp = resolveOverlayViewportSize();
  const floorY = readCategoryChipFloorY(hub);
  const maxX = Math.max(ANCHOR_EDGE_PAD_PX, vp.left + vp.width - ANCHOR_EDGE_PAD_PX);
  const maxY = Math.max(floorY, vp.top + vp.height - ANCHOR_EDGE_PAD_PX);
  return {
    x: Math.max(ANCHOR_EDGE_PAD_PX, Math.min(maxX, point.x)),
    y: Math.max(floorY, Math.min(maxY, point.y))
  };
}

/** Map host/API verb action to Super Hub category. */
export function categoryForMenuAction(action?: string | number | null): SuperHubCategoryId {
  switch (normalizeMenuAction(action)) {
    case "file":
    case "reopen":
      return "file";
    case "favor":
    case "super":
      return "favor";
    case "bookmarks":
      return "bookmarks";
    case "text":
      return "text";
    case "clipboard":
      return "clipboard";
    case "window":
      return "window";
    default:
      return "window";
  }
}

/**
 * Resolve hub category from session. File-shaped roots must never fall into the
 * Alt+Tab window arc (happens when action is missing and defaults to window).
 */
export function resolveHubCategory(snap?: SuperMenuSessionSnapshot | null): SuperHubCategoryId {
  if (!snap) {
    return "window";
  }
  const raw = normalizeMenuAction(snap.action);
  const inferred = inferCategoryFromRoot(snap.root?.items);
  if (raw) {
    const fromAction = categoryForMenuAction(raw);
    if (fromAction === "window" && (inferred === "file" || inferred === "text")) {
      return inferred;
    }
    return fromAction;
  }
  return inferred ?? "window";
}

/** Center-category hub: windows as Alt+Tab-style arc with on-card actions; file/favor/text keep tree. */
export function SuperHub(props: SuperHubProps): JSX.Element {
  const { seedSession, hostMenuAnchor, onDismiss, onStatus } = props;
  const hubRef = useRef<HTMLDivElement>(null);
  // Viewport client coords — columns are position:fixed next to the pointer.
  const initialAnchor = hostMenuAnchor ?? defaultMenuAnchorClient();
  const pointerRef = useRef(initialAnchor);
  /** Percentage of overlay/viewport so resize/scale keeps approximate placement. */
  const anchorPctRef = useRef<MenuAnchorPct>(
    clientPointToAnchorPct(initialAnchor.x, initialAnchor.y)
  );
  const [menuAnchor, setMenuAnchor] = useState(() => initialAnchor);
  const [rootMinTop, setRootMinTop] = useState(ANCHOR_EDGE_PAD_PX);
  const [category, setCategory] = useState<SuperHubCategoryId>(() =>
    resolveHubCategory(seedSession)
  );
  const [busy, setBusy] = useState(false);
  const [fileCustomDirsOpen, setFileCustomDirsOpen] = useState(false);
  const [session, setSession] = useState<SuperMenuSessionSnapshot | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [actions, setActions] = useState<SuperMenuNode[]>([]);
  const [actionsBusy, setActionsBusy] = useState(false);
  const mountedRef = useRef(true);
  const lifetimeRef = useRef(0);
  const categoryRef = useRef(category);
  const seedSessionRef = useRef(seedSession);
  const categoryRequestRef = useRef(0);
  const acceptedSessionRef = useRef<SuperMenuSessionSnapshot | null>(null);
  const selectedNodeRef = useRef<string | null>(null);

  // Host reopens invalidate old callbacks before passive effects run.
  if (seedSessionRef.current !== seedSession) {
    seedSessionRef.current = seedSession;
    lifetimeRef.current += 1;
    categoryRequestRef.current += 1;
    acceptedSessionRef.current = null;
  }

  useLayoutEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      lifetimeRef.current += 1;
      categoryRequestRef.current += 1;
      acceptedSessionRef.current = null;
    };
  }, []);

  const changeCategory = useCallback((id: SuperHubCategoryId): void => {
    if (categoryRef.current !== id) {
      categoryRef.current = id;
      lifetimeRef.current += 1;
      categoryRequestRef.current += 1;
      acceptedSessionRef.current = null;
      setSession(null);
      setSelectedId(null);
      setActions([]);
      setActionsBusy(false);
    }
    setCategory(id);
  }, []);

  const isSessionOwnerCurrent = useCallback((owner: HubSessionOwner): boolean =>
    mountedRef.current && lifetimeRef.current === owner.lifetime &&
    categoryRef.current === owner.category && categoryRequestRef.current === owner.request &&
    acceptedSessionRef.current?.sessionId === owner.sessionId, []);

  const captureSessionOwner = useCallback((): HubSessionOwner | null => {
    if (!session) {
      return null;
    }
    const owner = {
      category, lifetime: lifetimeRef.current, request: categoryRequestRef.current,
      sessionId: session.sessionId
    };
    return isSessionOwnerCurrent(owner) ? owner : null;
  }, [category, isSessionOwnerCurrent, session]);

  const activeCat = CATEGORIES.find((c) => c.id === category) ?? CATEGORIES[0];

  const applySessionForCategory = useCallback(
    (id: SuperHubCategoryId, snap: SuperMenuSessionSnapshot): void => {
      acceptedSessionRef.current = snap;
      // Also refresh window actions when reusing the same host seed object.
      setSession({ ...snap });
      if (id === "window") {
        const windows = (snap.root.items ?? []).filter(
          (n) => n.kind !== "Separator" && n.role !== "setting"
        );
        const preferred =
          windows.find((n) => (n.title || "").includes("前台")) ?? windows[0] ?? null;
        setSelectedId(preferred?.id ?? null);
      } else {
        setSelectedId(snap.root.items[0]?.id ?? null);
      }
      setActions([]);
      const cat = CATEGORIES.find((c) => c.id === id);
      onStatus?.(
        snap.message?.trim() ||
          `${cat?.label ?? id} · ${(snap.root.items ?? []).filter((n) => n.kind !== "Separator").length} 项`
      );
    },
    [onStatus]
  );

  const loadCategory = useCallback(
    async (id: SuperHubCategoryId): Promise<void> => {
      if (!mountedRef.current || categoryRef.current !== id || seedSessionRef.current !== seedSession) {
        return;
      }
      const cat = CATEGORIES.find((c) => c.id === id);
      if (!cat) {
        return;
      }
      const lifetime = lifetimeRef.current;
      const request = ++categoryRequestRef.current;
      const isCurrent = (): boolean => mountedRef.current && lifetimeRef.current === lifetime &&
        categoryRequestRef.current === request && categoryRef.current === id &&
        seedSessionRef.current === seedSession;
      acceptedSessionRef.current = null;
      setActionsBusy(false);

      if (!cat.menuAction) {
        setSession(null);
        setSelectedId(null);
        setActions([]);
        setBusy(false);
        onStatus?.(id === "clipboard" ? "剪贴板" : `${cat.label}`);
        return;
      }

      // Reuse host-pushed session when it matches this category (avoids duplicate create).
      if (seedSession && resolveHubCategory(seedSession) === id) {
        applySessionForCategory(id, seedSession);
        setBusy(false);
        return;
      }

      setBusy(true);
      try {
        if (USE_SUPER_MENU_MOCK) {
          const snap = buildSuperMenuDevPreviewSession();
          applySessionForCategory(id, snap);
          onStatus?.(`Mock · ${cat.label}`);
          return;
        }

        const snap = await menuApi.createSession({ action: cat.menuAction });
        if (!isCurrent()) {
          return;
        }
        applySessionForCategory(id, { ...snap, action: snap.action ?? cat.menuAction });
      } catch (err) {
        if (!isCurrent()) {
          return;
        }
        setSession(null);
        setSelectedId(null);
        setActions([]);
        onStatus?.((err as Error).message || `加载${cat.label}失败`);
      } finally {
        if (isCurrent()) {
          setBusy(false);
        }
      }
    },
    [applySessionForCategory, onStatus, seedSession]
  );

  useEffect(() => {
    void loadCategory(category);
  }, [category, loadCategory]);

  // Host re-open may remount SuperHub; keep category aligned with session content.
  useLayoutEffect(() => {
    if (!seedSession) {
      return;
    }
    changeCategory(resolveHubCategory(seedSession));
  }, [changeCategory, seedSession?.sessionId, seedSession?.action]);

  const treeOwner = captureSessionOwner();
  const dismissTree = useCallback((): void => {
    if (treeOwner && isSessionOwnerCurrent(treeOwner)) {
      onDismiss();
    }
  }, [isSessionOwnerCurrent, onDismiss, treeOwner]);
  const statusTree = useCallback((message: string): void => {
    if (treeOwner && isSessionOwnerCurrent(treeOwner)) {
      onStatus?.(message);
    }
  }, [isSessionOwnerCurrent, onStatus, treeOwner]);
  const patchTreeSession = useCallback((snapshot: SuperMenuSessionSnapshot): void => {
    if (!treeOwner || !isSessionOwnerCurrent(treeOwner) || snapshot.sessionId !== treeOwner.sessionId) {
      return;
    }
    acceptedSessionRef.current = snapshot;
    setSession(snapshot);
  }, [isSessionOwnerCurrent, treeOwner]);
  const refreshTree = useCallback(async (): Promise<void> => {
    if (treeOwner && isSessionOwnerCurrent(treeOwner)) {
      await loadCategory(treeOwner.category);
    }
  }, [isSessionOwnerCurrent, loadCategory, treeOwner]);

  const windows = useMemo(() => {
    if (!session || category !== "window") {
      return [];
    }
    return (session.root.items ?? []).filter(
      (n) => n.kind !== "Separator" && n.role !== "setting" && isWindowNode(n)
    );
  }, [category, session]);

  const fileSettingsNode = useMemo(() => {
    if (!session || category !== "file") {
      return null;
    }
    return (session.root.items ?? []).find((n) => isSettingNode(n)) ?? null;
  }, [category, session]);

  const fileMainSession = useMemo((): SuperMenuSessionSnapshot | null => {
    if (!session || category !== "file") {
      return null;
    }
    return {
      ...session,
      style: {
        ...session.style,
        menuFontSize: Math.min(session.style.menuFontSize, 12),
        iconSize: Math.min(session.style.iconSize, 14),
        menuMaxWidth: Math.min(session.style.menuMaxWidth, 240)
      },
      root: {
        ...session.root,
        items: collapseSeparators(
          (session.root.items ?? []).filter((n) => !isSettingNode(n))
        )
      }
    };
  }, [category, session]);

  const treeSession =
    category === "file"
      ? fileMainSession
      : category === "favor" || category === "bookmarks" || category === "text"
        ? session
        : null;

  /** Empty tree with host message (e.g. browser bookmarks unavailable). */
  const treeErrorMessage = useMemo(() => {
    if (!treeSession) {
      return null;
    }
    const items = treeSession.root?.items ?? [];
    if (items.some((n) => n.kind !== "Separator")) {
      return null;
    }
    const msg =
      treeSession.message?.trim() ||
      treeSession.root?.message?.trim() ||
      (treeSession.root?.status === "Error" ? "加载失败" : "");
    return msg || null;
  }, [treeSession]);

  const snapMenuAnchor = useCallback((clientX: number, clientY: number): void => {
    pointerRef.current = { x: clientX, y: clientY };
  }, []);

  const applyMenuAnchorPoint = useCallback((point: { x: number; y: number }): void => {
    const clamped = clampMenuAnchorNearPointer(point, hubRef.current);
    pointerRef.current = clamped;
    anchorPctRef.current = clientPointToAnchorPct(clamped.x, clamped.y);
    setRootMinTop(readCategoryChipFloorY(hubRef.current));
    setMenuAnchor({
      x: clamped.x + MENU_ANCHOR_NUDGE.x,
      y: clamped.y + MENU_ANCHOR_NUDGE.y
    });
  }, []);

  const reapplyAnchorFromPct = useCallback((): void => {
    applyMenuAnchorPoint(anchorPctToClientPoint(anchorPctRef.current));
  }, [applyMenuAnchorPoint]);

  useEffect(() => {
    const onMove = (e: MouseEvent): void => {
      snapMenuAnchor(e.clientX, e.clientY);
    };
    window.addEventListener("mousemove", onMove, { passive: true });
    return () => window.removeEventListener("mousemove", onMove);
  }, [snapMenuAnchor]);

  // Host open: seed from converted screen cursor; FE owns clamp + % persistence.
  useEffect(() => {
    if (!hostMenuAnchor) {
      return;
    }
    applyMenuAnchorPoint(hostMenuAnchor);
  }, [applyMenuAnchorPoint, hostMenuAnchor]);

  // Tree open / category switch: re-clamp last pointer once the chip bar is measurable.
  useLayoutEffect(() => {
    if (!treeSession) {
      return;
    }
    applyMenuAnchorPoint(pointerRef.current);
  }, [applyMenuAnchorPoint, category, treeSession?.sessionId]);

  // Resize / UI scale: restore pixel left/top from stored percentages.
  useEffect(() => {
    const onViewportChange = (): void => {
      reapplyAnchorFromPct();
    };
    window.addEventListener("resize", onViewportChange);
    const vv = window.visualViewport;
    vv?.addEventListener("resize", onViewportChange);
    vv?.addEventListener("scroll", onViewportChange);
    return () => {
      window.removeEventListener("resize", onViewportChange);
      vv?.removeEventListener("resize", onViewportChange);
      vv?.removeEventListener("scroll", onViewportChange);
    };
  }, [reapplyAnchorFromPct]);

  const selectedIndex = useMemo(() => {
    if (!selectedId) {
      return 0;
    }
    const i = windows.findIndex((w) => w.id === selectedId);
    return i >= 0 ? i : 0;
  }, [selectedId, windows]);

  const selected = windows[selectedIndex] ?? null;
  selectedNodeRef.current = selected?.id ?? null;

  useEffect(() => {
    const owner = captureSessionOwner();
    if (category !== "window" || !session || !selected || !owner) {
      setActions([]);
      setActionsBusy(false);
      return;
    }

    let cancelled = false;
    const isCurrent = (): boolean => !cancelled && isSessionOwnerCurrent(owner) &&
      selectedNodeRef.current === selected.id;
    setActionsBusy(true);
    void (async () => {
      try {
        if (USE_SUPER_MENU_MOCK) {
          if (isCurrent()) {
            setActions([]);
          }
          return;
        }
        const page = await menuApi.getChildren(session.sessionId, selected.id);
        if (!isCurrent()) {
          return;
        }
        setActions((page.items ?? []).filter((n) => n.kind !== "Separator"));
      } catch (err) {
        if (isCurrent()) {
          setActions([]);
          onStatus?.((err as Error).message || "加载窗口操作失败");
        }
      } finally {
        if (isCurrent()) {
          setActionsBusy(false);
        }
      }
    })();

    return () => {
      cancelled = true;
    };
  }, [captureSessionOwner, category, isSessionOwnerCurrent, onStatus, selected, session]);

  const runNode = useCallback(
    async (node: SuperMenuNode): Promise<void> => {
      const owner = captureSessionOwner();
      if (!session || !owner) {
        return;
      }
      try {
        const result = await menuApi.invoke(session.sessionId, node.id);
        if (!isSessionOwnerCurrent(owner)) {
          return;
        }
        if (result.message) {
          onStatus?.(result.message);
        }
        if (result.patchedItem) {
          setActions((prev) =>
            prev.map((n) => (n.id === result.patchedItem!.id ? result.patchedItem! : n))
          );
        }
        if (classifyAction(node) === "close" || classifyAction(node) === "kill") {
          await loadCategory("window");
          return;
        }
        if (result.closeMenu) {
          // Card actions usually stay open; only leave hub on activate if host says so.
          if (node.kind === "Command" && !node.hasChildren) {
            // keep open for toggles
          }
        }
      } catch (err) {
        if (isSessionOwnerCurrent(owner)) {
          onStatus?.((err as Error).message || "操作失败");
        }
      }
    },
    [captureSessionOwner, isSessionOwnerCurrent, loadCategory, onStatus, session]
  );

  const activateWindow = useCallback(async (): Promise<void> => {
    const owner = captureSessionOwner();
    if (!session || !selected || !owner) {
      return;
    }
    try {
      await menuApi.invoke(session.sessionId, selected.id);
      if (!isSessionOwnerCurrent(owner)) {
        return;
      }
      onStatus?.(`切换到：${selected.title}`);
      onDismiss();
    } catch (err) {
      if (isSessionOwnerCurrent(owner)) {
        onStatus?.((err as Error).message || "激活窗口失败");
      }
    }
  }, [captureSessionOwner, isSessionOwnerCurrent, onDismiss, onStatus, selected, session]);

  const setOpacity = useCallback(
    async (node: SuperMenuNode, value: number): Promise<void> => {
      const owner = captureSessionOwner();
      if (!session || !owner) {
        return;
      }
      try {
        const result = await menuApi.setValue(session.sessionId, node.id, { value });
        if (!isSessionOwnerCurrent(owner)) {
          return;
        }
        if (result.patchedItem) {
          setActions((prev) =>
            prev.map((n) => (n.id === result.patchedItem!.id ? result.patchedItem! : n))
          );
        }
      } catch (err) {
        if (isSessionOwnerCurrent(owner)) {
          onStatus?.((err as Error).message || "设置透明度失败");
        }
      }
    },
    [captureSessionOwner, isSessionOwnerCurrent, onStatus, session]
  );

  const selectByOffset = useCallback(
    (delta: number) => {
      if (windows.length === 0) {
        return;
      }
      const next = (selectedIndex + delta + windows.length * 8) % windows.length;
      setSelectedId(windows[next].id);
    },
    [selectedIndex, windows]
  );

  useEffect(() => {
    const onKey = (e: KeyboardEvent): void => {
      if (e.key === "Escape") {
        e.preventDefault();
        onDismiss();
        return;
      }
      if (category !== "window" || windows.length === 0) {
        return;
      }
      if (e.key === "ArrowLeft") {
        e.preventDefault();
        selectByOffset(-1);
      } else if (e.key === "ArrowRight") {
        e.preventDefault();
        selectByOffset(1);
      } else if (e.key === "Enter") {
        e.preventDefault();
        void activateWindow();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [activateWindow, category, onDismiss, selectByOffset, windows.length]);

  const wheelAccumRef = useRef(0);

  const onArcWheel = useCallback(
    (e: WheelEvent<HTMLDivElement>) => {
      if (windows.length === 0) {
        return;
      }
      e.preventDefault();
      e.stopPropagation();
      // Prefer vertical wheel; fall back to horizontal trackpad tilt.
      const dominant =
        Math.abs(e.deltaY) >= Math.abs(e.deltaX) ? e.deltaY : e.deltaX;
      if (dominant === 0) {
        return;
      }

      wheelAccumRef.current += dominant;
      const threshold = e.deltaMode === 1 ? 1 : 48; // line vs pixel
      if (Math.abs(wheelAccumRef.current) < threshold) {
        return;
      }
      selectByOffset(wheelAccumRef.current > 0 ? 1 : -1);
      wheelAccumRef.current = 0;
    },
    [selectByOffset, windows.length]
  );

  const topmostAction = useMemo(
    () => actions.find((a) => classifyAction(a) === "topmost") ?? null,
    [actions]
  );

  const chromeActions = useMemo(() => {
    const order: WindowQuickKind[] = ["minimize", "maximize", "close", "kill"];
    const map = new Map<WindowQuickKind, SuperMenuNode>();
    for (const a of actions) {
      const k = classifyAction(a);
      if (k !== "other" && k !== "opacity" && k !== "topmost" && !map.has(k)) {
        map.set(k, a);
      }
    }
    return order.map((k) => map.get(k)).filter(Boolean) as SuperMenuNode[];
  }, [actions]);

  const opacityNode = useMemo(
    () => actions.find((a) => classifyAction(a) === "opacity" && a.kind === "Value") ?? null,
    [actions]
  );

  const [opacityLocal, setOpacityLocal] = useState<number | null>(null);
  const opacityDraggingRef = useRef(false);

  useEffect(() => {
    if (!opacityNode?.value) {
      setOpacityLocal(null);
      return;
    }
    if (!opacityDraggingRef.current) {
      setOpacityLocal(opacityNode.value.current);
    }
  }, [opacityNode?.id, opacityNode?.value?.current]);

  const opacityPercent =
    opacityNode?.value && opacityLocal != null && opacityNode.value.max > 0
      ? Math.round((opacityLocal / opacityNode.value.max) * 100)
      : null;

  return (
    <div
      ref={hubRef}
      className={[
        "super-hub",
        category === "window" ? "super-hub--window" : "",
        category === "clipboard" ? "super-hub--clipboard" : "",
        activeCat.usesTree ? "super-hub--tree" : ""
      ]
        .filter(Boolean)
        .join(" ")}
    >
      {/*
        Passive near-invisible fill: keeps empty pixels hittable for the 1/255
        WebView capture surface. It no longer judges dismiss (the top-level
        onMouseDownCapture in SuperMenuOverlayPage owns that), so it is a plain
        non-interactive div — NOT a button — to avoid matching INTERACTIVE_SELECTOR.
      */}
      <div className="super-hub-backdrop" aria-hidden />
      <nav className="super-hub-categories" role="tablist" aria-label="Hub 分类">
        {CATEGORIES.map((c) => (
          <button
            key={c.id}
            type="button"
            role="tab"
            aria-selected={category === c.id}
            className={[
              "super-hub-category",
              category === c.id ? "is-active" : ""
            ]
              .filter(Boolean)
              .join(" ")}
            disabled={busy}
            onMouseDown={(e) => e.stopPropagation()}
            onClick={(e) => {
              e.stopPropagation();
              // Category switch: place tree near the click (clamped below chip bar).
              applyMenuAnchorPoint({ x: e.clientX, y: e.clientY });
              changeCategory(c.id);
            }}
          >
            <span className="super-hub-category-icon">
              <IconControl file={c.icon} size={28} />
            </span>
            <span className="super-hub-category-label">{c.label}</span>
          </button>
        ))}
      </nav>

      <div
        className={[
          "super-hub-body",
          activeCat.usesTree ? "super-hub-body--tree" : "",
          category === "window" ? "super-hub-body--window" : "",
          category === "clipboard" ? "super-hub-body--clipboard" : ""
        ]
          .filter(Boolean)
          .join(" ")}
      >
        {category === "window" ? (
          <div className="super-hub-window">
            <div
              className={[
                "super-hub-card-toolbar",
                selected && (topmostAction || chromeActions.length > 0) ? "is-visible" : ""
              ]
                .filter(Boolean)
                .join(" ")}
              onClick={(e) => e.stopPropagation()}
              onMouseDown={(e) => e.stopPropagation()}
            >
              {selected && topmostAction ? (
                <button
                  type="button"
                  className={[
                    "super-hub-card-chrome-btn",
                    "super-hub-card-chrome-btn--pin",
                    topmostAction.check?.isChecked ? "is-on" : ""
                  ]
                    .filter(Boolean)
                    .join(" ")}
                  disabled={actionsBusy || topmostAction.isEnabled === false}
                  title={topmostAction.title}
                  onClick={() => {
                    void runNode(topmostAction);
                  }}
                >
                  {actionButtonLabel(topmostAction)}
                </button>
              ) : null}
              {selected
                ? chromeActions.map((a) => {
                    const kind = classifyAction(a);
                    return (
                      <button
                        key={a.id}
                        type="button"
                        className={[
                          "super-hub-card-chrome-btn",
                          a.kind === "Check" && a.check?.isChecked ? "is-on" : "",
                          kind === "close" || kind === "kill" ? "is-danger" : ""
                        ]
                          .filter(Boolean)
                          .join(" ")}
                        disabled={actionsBusy || a.isEnabled === false}
                        title={a.title}
                        onClick={() => {
                          void runNode(a);
                        }}
                      >
                        {chromeButtonLabel(a, kind)}
                      </button>
                    );
                  })
                : null}
            </div>

            <div
              className="super-hub-arc"
              aria-label="窗口切换"
              onWheel={onArcWheel}
            >
              {windows.length === 0 ? (
                <div className="super-hub-empty">{busy ? "加载中…" : "没有可用窗口"}</div>
              ) : (
                buildArcSlots(windows.length, selectedIndex).map(({ index, offset }) => {
                  const w = windows[index];
                  const abs = Math.abs(offset);
                  const selectedCard = offset === 0;
                  const rotate = offset * 5.5;
                  const translateX = offset * 210;
                  const translateY = abs * 14;
                  const scale = 1 - abs * 0.085;
                  const z = 40 - abs;
                  return (
                    <div
                      key={w.id}
                      className={[
                        "super-hub-slot",
                        selectedCard ? "is-selected" : ""
                      ]
                        .filter(Boolean)
                        .join(" ")}
                      style={{
                        transform: `translateX(${translateX}px) translateY(${translateY}px) rotate(${rotate}deg) scale(${scale})`,
                        zIndex: z,
                        opacity: abs >= 3 ? 0.92 : 1 - abs * 0.04
                      }}
                    >
                      <div
                        role="button"
                        tabIndex={selectedCard ? 0 : -1}
                        className={[
                          "super-hub-card",
                          selectedCard ? "is-selected" : ""
                        ]
                          .filter(Boolean)
                          .join(" ")}
                        onClick={() => {
                          if (!selectedCard) {
                            setSelectedId(w.id);
                            return;
                          }
                          void activateWindow();
                        }}
                      >
                        <div className="super-hub-card-titlebar">
                          <span className="super-hub-card-titlebar-icon" aria-hidden>
                            <IconControl file={w.icon} size={16} />
                          </span>
                          <span
                            className="super-hub-card-titlebar-title"
                            title={w.description || w.title}
                          >
                            {w.title}
                          </span>
                        </div>
                        <div className="super-hub-card-preview">
                          <WindowCardPreview node={w} selected={selectedCard} />
                        </div>
                      </div>
                    </div>
                  );
                })
              )}
            </div>

            <div className="super-hub-detail">
              <div className="super-hub-detail-head">
                <div className="super-hub-detail-title">
                  {selected?.title || (busy ? "…" : "选择窗口")}
                </div>
              </div>

              <div
                className={[
                  "super-hub-opacity",
                  opacityNode?.value && opacityLocal != null ? "" : "is-placeholder"
                ]
                  .filter(Boolean)
                  .join(" ")}
                aria-hidden={!(opacityNode?.value && opacityLocal != null)}
              >
                {opacityNode?.value && opacityLocal != null ? (
                  <>
                    <span>
                      {opacityNode.title}
                      {opacityPercent != null ? ` ${opacityPercent}%` : ""}
                    </span>
                    <input
                      type="range"
                      min={opacityNode.value.min}
                      max={opacityNode.value.max}
                      step={opacityNode.value.step || 1}
                      value={opacityLocal}
                      onPointerDown={(e) => {
                        e.stopPropagation();
                        opacityDraggingRef.current = true;
                      }}
                      onChange={(e) => {
                        setOpacityLocal(Number(e.target.value));
                      }}
                      onPointerUp={(e) => {
                        e.stopPropagation();
                        opacityDraggingRef.current = false;
                        void setOpacity(
                          opacityNode,
                          Number((e.target as HTMLInputElement).value)
                        );
                      }}
                      onPointerCancel={() => {
                        opacityDraggingRef.current = false;
                        void setOpacity(opacityNode, opacityLocal);
                      }}
                    />
                  </>
                ) : (
                  <>
                    <span>不透明度</span>
                    <input type="range" min={0} max={100} value={100} disabled tabIndex={-1} />
                  </>
                )}
              </div>

              <p className="super-hub-hint">
                滚轮 / ← → 浏览 · 单击选中卡片激活 · Enter 激活 · Esc 关闭
                {actionsBusy ? " · 操作加载中…" : ""}
              </p>
            </div>
          </div>
        ) : null}

        {category === "clipboard" ? (
          <SuperHubClipboardPanel onDismiss={onDismiss} onStatus={onStatus} />
        ) : null}
      </div>

      {treeErrorMessage ? (
        <div className="super-hub-menu-layer">
          <div className="super-hub-tree-error" role="alert">
            {treeErrorMessage}
          </div>
        </div>
      ) : treeSession ? (
        <div className="super-hub-menu-layer">
          <SuperMenuTree
            session={treeSession}
            anchor={menuAnchor}
            layout="overlay"
            density="compact"
            rootPlacement="auto"
            rootMinTop={rootMinTop}
            onDismiss={dismissTree}
            onStatus={statusTree}
            onSessionPatch={patchTreeSession}
            onRefreshRoot={refreshTree}
          />
        </div>
      ) : null}

      {category === "file" ? (
        <div className="super-hub-file-footer">
          <button
            type="button"
            className="super-hub-file-settings"
            title="管理自定义目录"
            disabled={busy}
            onClick={() => setFileCustomDirsOpen(true)}
          >
            <span className="super-hub-file-settings-icon" aria-hidden>
              <IconControl file="fa:Light_FolderTree" size={14} />
            </span>
            <span>管理自定义目录</span>
          </button>
          {fileSettingsNode ? (
            <button
              type="button"
              className="super-hub-file-settings"
              title={fileSettingsNode.description || fileSettingsNode.title}
              disabled={busy || fileSettingsNode.isEnabled === false}
              onClick={() => {
                void runNode(fileSettingsNode);
              }}
            >
              <span className="super-hub-file-settings-icon" aria-hidden>
                <IconControl
                  file={fileSettingsNode.icon || "fa:Light_Cog"}
                  size={14}
                />
              </span>
              <span>{fileSettingsNode.title || "文件菜单设置"}</span>
            </button>
          ) : null}
        </div>
      ) : null}

      <SuperHubFileCustomDirsPanel
        open={fileCustomDirsOpen}
        onClose={() => setFileCustomDirsOpen(false)}
        onChanged={() => loadCategory("file")}
        onStatus={onStatus}
      />
    </div>
  );
}
