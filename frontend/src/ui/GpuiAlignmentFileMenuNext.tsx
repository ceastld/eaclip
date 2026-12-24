import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type MutableRefObject } from "react";
import { NextIcon, type NextIconName } from "./GpuiAlignmentNextStage";
import { BrowserColumns, BrowserInfo, BrowserSidebar, BrowserTools, browserSort, initialBrowserOptions, toggleSidebar, type BrowserOptions,
  DriveIcon, HOME, directories, drives, errorMessages, joinPath, locationName, normalizePath, parentPath, places, type Drive, type Entry } from "./GpuiAlignmentFileExplorerStage";
import type { SuperMenuSettings } from "./GpuiAlignmentSuperMenuSettings";
import "./GpuiAlignmentFileMenuNext.css";

// Uses the same fixed samples and view controls as the standalone preview.
export type FileMenuTarget = "dialog" | "explorer" | "other";
export const FILE_MENU_TARGETS: readonly { id: FileMenuTarget; label: string }[] = [
  { id: "dialog", label: "另存为" }, { id: "explorer", label: "资源管理器" }, { id: "other", label: "其它应用" }
];
export const TARGETS: Record<FileMenuTarget, { window: string; verb: string }> = {
  dialog: { window: "另存为 — 记事本", verb: "在另存为中定位" },
  explorer: { window: "资源管理器 — 项目资料", verb: "在资源管理器中转到" },
  other: { window: "Visual Studio Code", verb: "用资源管理器打开" }
};
export const OPENED = [
  { path: "C:\\Users\\demo\\Downloads", window: "资源管理器 · 下载" },
  { path: "D:\\素材", window: "资源管理器 · 素材" }
];
export const RECENT = ["D:\\项目\\项目索引.md", "C:\\Users\\demo\\Documents\\工作计划.docx", "C:\\Users\\demo\\Downloads\\会议纪要.pdf", "C:\\Users\\demo\\Pictures\\界面参考.png"];
export const DEFAULT_CUSTOM = ["D:\\项目", "C:\\Users\\demo\\Documents\\项目资料", "C:\\工具"];

// Same content top as every other category; the hint line sits in the strip row.
export const TOP = 116;
export const BOTTOM = 46;
export const GAP = 10;
export const CASCADE_WIDTH = 236;
const PANE_MIN_WIDTH = 330;
export const HOVER_OPEN_MS = 160;
export const HOVER_CLOSE_MS = 300;

export type MenuItem = {
  key: string; icon: NextIconName; label: string;
  path?: string; folder?: boolean; file?: boolean; group?: "opened" | "recent"; action?: "add" | "add-opened";
  source?: "custom" | "opened" | "drive"; drive?: Drive; meta?: string; disabled?: boolean;
};
type Cascade = { owner: string; source: { group?: "opened" | "recent"; path?: string }; top: number };
type Pane = { id: string; history: string[]; index: number; query: string; filtering: boolean; selected?: string; options: BrowserOptions; editing: boolean; draft: string };
type ListItem = { key: string; label: string; path: string; folder: boolean; entry?: Entry; place?: (typeof places)[number]; drive?: Drive };

export function leaf(path: string): string { return path.slice(path.lastIndexOf("\\") + 1); }
export function fileIcon(name: string): NextIconName {
  const extension = name.split(".").pop()?.toLowerCase() ?? "";
  return ["png", "jpg", "gif"].includes(extension) ? "image" : ["md", "txt", "docx", "pdf"].includes(extension) ? "text" : extension === "url" ? "link" : "file";
}
export function folderItem(path: string, source: MenuItem["source"], meta?: string): MenuItem {
  return { key: `${source}:${path}`, icon: "folder-closed", label: locationName(path), path, folder: true, source, meta };
}
export function sortEntries(entries: Entry[]): Entry[] {
  return [...entries].sort((left, right) => Number(!!right.folder) - Number(!!left.folder) || left.name.localeCompare(right.name, "zh-CN", { numeric: true }));
}
export function cascadeItems(source: Cascade["source"]): MenuItem[] {
  if (source.group === "opened") return OPENED.map((item) => folderItem(item.path, "opened", "已打开"));
  if (source.group === "recent") return RECENT.map((path) => ({ key: path, icon: fileIcon(path), label: leaf(path), path, file: true, meta: leaf(parentPath(path)) }));
  const path = source.path ?? HOME;
  if (errorMessages[path]) return [{ key: "error", icon: "close", label: errorMessages[path], disabled: true }];
  const entries = directories[path];
  if (!entries) return [{ key: "unknown", icon: "folder-closed", label: "固定样例中没有此目录", disabled: true }];
  if (!entries.length) return [{ key: "empty", icon: "folder-open", label: "空文件夹", disabled: true }];
  return sortEntries(entries).map((entry) => entry.folder
    ? { key: joinPath(path, entry.name), icon: "folder-closed", label: entry.name, path: joinPath(path, entry.name), folder: true }
    : { key: joinPath(path, entry.name), icon: entry.icon ?? "file", label: entry.name, path: joinPath(path, entry.name), file: true, meta: entry.size });
}
function newPane(id: string, path: string): Pane {
  return { id, history: [normalizePath(path)], index: 0, query: "", filtering: false, options: initialBrowserOptions, editing: false, draft: "" };
}
function paneLocation(pane: Pane): string { return pane.history[pane.index] ?? HOME; }
export function itemMeta(item: MenuItem): JSX.Element | null {
  if (item.drive) {
    const drive = item.drive;
    return drive.used == null ? <span className="fm-row-meta">容量未知</span>
      : <span className="fm-row-meta fm-capacity-inline"><span className={`fm-capacity${drive.used >= 0.9 ? " is-low" : ""}`} aria-hidden><i style={{ width: `${drive.used * 100}%` }} /></span>{drive.free}</span>;
  }
  return item.meta ? <span className="fm-row-meta">{item.meta}</span> : null;
}
/** "exact" when the location is the folder itself, "inside" for any subfolder. */
export function folderMatch(location: string, path: string): "exact" | "inside" | undefined {
  const here = location.toLowerCase().replace(/\\$/, "");
  const base = path.toLowerCase().replace(/\\$/, "");
  return here === base ? "exact" : here.startsWith(`${base}\\`) ? "inside" : undefined;
}
/** Root rows shared by every file menu flow, so proposals differ only in interaction. */
export function fileMenuRootItems(customDirs: readonly string[], expandOpenedFolder: boolean): (MenuItem | null)[] {
  return [
    { key: "add", icon: "plus", label: "添加目录…", action: "add" },
    { key: "add-opened", icon: "folder-open", label: "添加已打开的文件夹…", action: "add-opened" },
    null,
    ...(expandOpenedFolder ? OPENED.map((item) => folderItem(item.path, "opened", "已打开"))
      : [{ key: "opened", icon: "folder-open", label: "打开的文件夹", group: "opened", meta: String(OPENED.length) } satisfies MenuItem]),
    null,
    ...customDirs.map((path) => folderItem(path, "custom")),
    null,
    ...drives.map((drive): MenuItem => ({ key: `drive:${drive.path}`, icon: "desktop", label: drive.name, path: drive.path, folder: true, source: "drive", drive })),
    null,
    { key: "recent", icon: "list", label: "最近使用的文件", group: "recent" }
  ];
}

export function GpuiAlignmentFileMenuNext({ visible, settings, target, stageSize, keyHandler, onNotice, onDismiss, toggle = false, hintAt }: {
  visible: boolean;
  settings: SuperMenuSettings;
  target: FileMenuTarget;
  stageSize: { width: number; height: number };
  keyHandler: MutableRefObject<((event: KeyboardEvent<HTMLElement>) => boolean) | null>;
  onNotice: (message: string) => void;
  onDismiss: () => void;
  /** 2026-10-28 proposal A: the row that opened the browser folds it again. */
  toggle?: boolean;
  /** Target/hint line position from the stage; null hides it (settings open, no room). */
  hintAt: CSSProperties | null;
}): JSX.Element {
  const [customDirs, setCustomDirs] = useState(DEFAULT_CUSTOM);
  const [cascades, setCascades] = useState<Cascade[]>([]);
  const [panes, setPanes] = useState<Pane[]>([]);
  const [activePane, setActivePane] = useState<string>();
  const [moreMenu, setMoreMenu] = useState<string>();
  const nextPane = useRef(1);
  const openTimer = useRef<ReturnType<typeof setTimeout>>();
  const closeTimer = useRef<ReturnType<typeof setTimeout>>();
  const rootRef = useRef<HTMLDivElement>(null);
  const rootRows = useRef(new Map<string, HTMLButtonElement>());
  const paneBodies = useRef(new Map<string, HTMLDivElement>());
  const filterInputs = useRef(new Map<string, HTMLInputElement>());
  const browsing = panes.length > 0;
  const active = panes.find((pane) => pane.id === activePane) ?? panes[0];
  const activeLocation = active ? paneLocation(active) : undefined;
  const route = TARGETS[target];
  const clickBrowses = target !== "dialog" && settings.preferInternalBrowser;
  const rootWidth = Math.min(settings.menuMaxWidth, Math.max(200, Math.round(stageSize.width * 0.3)));
  const rootLeft = 12;
  const paneLeft = rootLeft + rootWidth + GAP;
  const returnRow = useRef<string>();
  const workspace = !toggle && browsing;
  const availableWidth = stageSize.width - 48;
  const stacked = availableWidth < 2 * (360 + 6 + 2) + 6;
  const canSplit = toggle ? stageSize.width - paneLeft - 12 >= PANE_MIN_WIDTH * 2 + 8
    : availableWidth >= 374 && stageSize.height - 48 >= 50 + (stacked ? 566 : 280);
  const rowHeight = Math.max(28, Math.round(settings.menuFontSize * 1.25 + 10));

  const rootItems = fileMenuRootItems(customDirs, settings.expandOpenedFolder);
  const focusableRoot = rootItems.filter((item): item is MenuItem => !!item);
  // Proposal A: the deepest root row containing the active folder owns the
  // browser. It stays marked while browsing below it and folds on a click.
  const owner = toggle && activeLocation && activeLocation !== HOME
    ? focusableRoot.filter((item) => item.path && folderMatch(activeLocation, item.path)).sort((left, right) => right.path!.length - left.path!.length)[0] : undefined;
  const ownerExact = !!owner && folderMatch(activeLocation!, owner.path!) === "exact";
  const [bridgeTop, setBridgeTop] = useState<number>();
  const [, setRootScroll] = useState(0);
  const foldAll = useRef<() => void>();
  foldAll.current = () => closeAllPanes(owner?.key);

  useEffect(() => () => { clearTimeout(openTimer.current); clearTimeout(closeTimer.current); }, []);
  useLayoutEffect(() => {
    const row = owner ? rootRows.current.get(owner.key) : undefined;
    const column = row?.offsetParent as HTMLElement | null | undefined;
    if (!row || !column) { setBridgeTop(undefined); return; }
    const top = row.offsetTop - column.scrollTop;
    setBridgeTop(top >= 0 && top + row.offsetHeight <= column.clientHeight + 4 ? column.offsetTop + column.clientTop + top : undefined);
  });
  useEffect(() => {
    // Proposal A: an empty spot on the stage folds the browser first; the
    // menu itself still needs Esc or a target to go away.
    if (!toggle || !browsing || !visible) return;
    const fold = (event: PointerEvent) => { if (event.target instanceof Element && event.target.matches("[data-gpui-alignment-stage]")) foldAll.current?.(); };
    window.addEventListener("pointerdown", fold, true);
    return () => window.removeEventListener("pointerdown", fold, true);
  }, [toggle, browsing, visible]);
  useEffect(() => {
    if (visible) return;
    cancelTimers();
    setCascades([]); setMoreMenu(undefined);
    if (!toggle) { setPanes([]); setActivePane(undefined); }
    if (rootRef.current?.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
  }, [visible, toggle]);
  useEffect(() => {
    if (!cascades.length) return;
    const close = (event: PointerEvent) => { if (!(event.target instanceof Element && event.target.closest(".fm-root"))) setCascades([]); };
    window.addEventListener("pointerdown", close, true);
    return () => window.removeEventListener("pointerdown", close, true);
  }, [cascades.length]);
  useEffect(() => {
    if (!moreMenu) return;
    const close = (event: PointerEvent) => { if (!(event.target instanceof Element && event.target.closest(".fm-more, [data-fm-more-toggle]"))) setMoreMenu(undefined); };
    window.addEventListener("pointerdown", close, true);
    return () => window.removeEventListener("pointerdown", close, true);
  }, [moreMenu]);
  useEffect(() => {
    keyHandler.current = (event) => {
      if (!visible || (event.target instanceof Node && rootRef.current?.contains(event.target))) return false;
      if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return false;
      const list = focusableRoot;
      rootRows.current.get((event.key === "ArrowDown" ? list[0] : list[list.length - 1]).key)?.focus();
      return true;
    };
    return () => { keyHandler.current = null; };
  });

  function cancelTimers(): void { clearTimeout(openTimer.current); clearTimeout(closeTimer.current); }
  function scheduleClose(): void { clearTimeout(closeTimer.current); closeTimer.current = setTimeout(() => setCascades([]), HOVER_CLOSE_MS); }
  function anchorTop(row: HTMLElement): number {
    const column = row.offsetParent as HTMLElement | null;
    return (column?.offsetTop ?? TOP) + row.offsetTop - (column?.scrollTop ?? 0);
  }
  function openCascade(level: number, item: MenuItem, row: HTMLElement, delay: number): void {
    clearTimeout(openTimer.current);
    const source = item.group ? { group: item.group } : item.folder ? { path: item.path } : undefined;
    const apply = () => setCascades((old) => {
      const kept = old.slice(0, level);
      return source ? [...kept, { owner: item.key, source, top: anchorTop(row) }] : kept;
    });
    if (delay <= 0) apply(); else openTimer.current = setTimeout(apply, delay);
  }

  function addPane(path: string, split: boolean, source = active?.id): void {
    cancelTimers();
    const location = normalizePath(path);
    if (!browsing) {
      returnRow.current = cascades[0]?.owner ?? focusableRoot.find(item => item.path && folderMatch(location, item.path))?.key;
    } else if (!toggle && split && !canSplit && panes.length === 1) {
      onNotice("当前屏幕空间不足，无法并排浏览");
      return;
    } else if (!(split && panes.length < 2 && canSplit)) {
      const other = !toggle && split ? panes.find(pane => pane.id !== source) : undefined;
      navigatePane(other?.id ?? active!.id, location);
      return;
    }
    const id = `pane-${nextPane.current++}`;
    setPanes((old) => [...old, newPane(id, location)]);
    setActivePane(id);
    requestAnimationFrame(() => paneBodies.current.get(id)?.focus({ preventScroll: true }));
  }
  function updatePane(id: string, change: (pane: Pane) => Pane): void {
    setPanes((old) => old.map((pane) => pane.id === id ? change(pane) : pane));
  }
  function navigatePane(id: string, path: string): void {
    const next = normalizePath(path);
    setActivePane(id);
    updatePane(id, (pane) => paneLocation(pane) === next ? { ...pane, editing: false }
      : { ...pane, history: [...pane.history.slice(0, pane.index + 1), next], index: pane.index + 1, query: "", filtering: false, selected: undefined, editing: false });
    requestAnimationFrame(() => paneBodies.current.get(id)?.focus({ preventScroll: true }));
  }
  function closePane(id: string, focusKey?: string): void {
    const remaining = panes.filter((pane) => pane.id !== id);
    setPanes(remaining);
    setMoreMenu(undefined);
    if (activePane === id) setActivePane(remaining[0]?.id);
    const current = remaining.length ? undefined : focusKey ?? returnRow.current ?? focusableRoot.find((item) => item.folder)?.key;
    requestAnimationFrame(() => { if (remaining[0]) paneBodies.current.get(remaining[0].id)?.focus({ preventScroll: true }); else if (current) rootRows.current.get(current)?.focus({ preventScroll: true }); });
  }
  function closeAllPanes(focusKey?: string): void {
    setPanes([]); setActivePane(undefined); setMoreMenu(undefined); setCascades([]);
    const current = focusKey ?? focusableRoot.find((item) => item.folder)?.key;
    requestAnimationFrame(() => { if (current) rootRows.current.get(current)?.focus({ preventScroll: true }); });
  }

  /** One click always means "go there"; the open browser is simply the nearest place to go. */
  function activate(item: MenuItem, event: { ctrlKey: boolean; metaKey: boolean }): void {
    cancelTimers();
    if (item.disabled) return;
    if (item.action === "add") { onNotice("预览：选择文件夹并加入文件菜单（菜单保持打开）"); return; }
    if (item.action === "add-opened") { onNotice("预览：把已打开的资源管理器文件夹加入文件菜单"); return; }
    if (item.group) {
      const row = rootRows.current.get(item.key);
      if (row) openCascade(0, item, row, 0);
      return;
    }
    if (item.file && item.path) { setCascades([]); onNotice(`预览：用默认应用打开「${leaf(item.path)}」，菜单收起`); onDismiss(); return; }
    if (!item.folder || !item.path) return;
    const split = event.ctrlKey || event.metaKey;
    if (toggle && browsing && !split) {
      // Second click on a folder that a browser already shows folds that browser.
      const shown = [active, ...panes.filter((pane) => pane !== active)].find((pane) => pane && folderMatch(paneLocation(pane), item.path!) === "exact");
      if (shown) { setCascades([]); closePane(shown.id, item.key); return; }
    }
    if (browsing || split || clickBrowses) { setCascades([]); addPane(item.path, split); return; }
    setCascades([]);
    if (item.source === "opened") onNotice(`预览：切换到已打开的「${locationName(item.path)}」窗口`);
    else onNotice(`预览：${route.verb}「${locationName(item.path)}」 · 目标 ${route.window}`);
    onDismiss();
  }
  function browseButton(item: MenuItem, mark?: "current" | "ancestor"): JSX.Element | null {
    if (toggle && mark && active) {
      return <span role="button" tabIndex={-1} className="fm-browse fm-fold" title="收起浏览栏（再点此行或 Esc）" aria-label={`收起 ${item.label} 的浏览栏`}
        onPointerDown={(event) => event.stopPropagation()} onMouseDown={(event) => event.preventDefault()}
        onClick={(event) => { event.stopPropagation(); setCascades([]); closePane(active.id, item.key); }}><NextIcon name="close" size={11} /></span>;
    }
    if (!item.folder || !item.path || browsing || clickBrowses) return null;
    return <span role="button" tabIndex={-1} className="fm-browse" title="在浏览栏打开（Ctrl+Enter）" aria-label={`在浏览栏打开 ${item.label}`}
      onPointerDown={(event) => event.stopPropagation()} onMouseDown={(event) => event.preventDefault()}
      onClick={(event) => { event.stopPropagation(); setCascades([]); addPane(item.path!, event.ctrlKey || event.metaKey); }}><NextIcon name="open-panel" size={13} /></span>;
  }
  function isCurrent(item: MenuItem): boolean {
    if (!browsing || !item.path || !activeLocation || activeLocation === HOME) return false;
    if (item.source === "drive") return activeLocation.toLowerCase().startsWith(item.path.toLowerCase()) && !focusableRoot.some((other) => other.source !== "drive" && other.path === activeLocation);
    return item.path === activeLocation;
  }
  function rowMark(item: MenuItem, level: number): "current" | "ancestor" | undefined {
    if (!toggle) return isCurrent(item) ? "current" : undefined;
    if (!item.path || !activeLocation || activeLocation === HOME) return undefined;
    if (level === 0) return owner?.key === item.key ? ownerExact ? "current" : "ancestor" : undefined;
    return folderMatch(activeLocation, item.path) === "exact" ? "current" : undefined;
  }
  function menuRow(item: MenuItem, level: number): JSX.Element {
    const open = cascades[level]?.owner === item.key;
    const canCascade = !!item.group || (!!item.folder && (!browsing || level > 0));
    const mark = rowMark(item, level);
    return <button type="button" key={item.key} role="menuitem" className={`fm-row${open ? " is-open" : ""}${mark ? ` is-${mark}` : ""}${toggle && mark && level === 0 ? " is-owner" : ""}${item.drive ? " is-drive" : ""}`}
      style={{ minHeight: rowHeight }} disabled={item.disabled} aria-haspopup={canCascade ? "menu" : undefined} aria-expanded={canCascade ? open : undefined}
      aria-current={mark === "current" ? "location" : undefined} title={item.path ?? item.label} data-fm-level={level} data-fm-key={item.key}
      ref={level === 0 ? (element) => { if (element) rootRows.current.set(item.key, element); else rootRows.current.delete(item.key); } : undefined}
      onPointerEnter={(event) => {
        cancelTimers();
        // With a browser docked, the root column is its sidebar: hovering
        // never covers the browser with a cascade. Clicking a group still can.
        if (level === 0 && browsing) { if (!cascades.length || cascades[0].owner === item.key) return; }
        if (canCascade) openCascade(level, item, event.currentTarget, cascades.length > level ? 90 : HOVER_OPEN_MS);
        else { const target = level; openTimer.current = setTimeout(() => setCascades((old) => old.slice(0, target)), HOVER_OPEN_MS); }
      }}
      onMouseDown={(event) => { if (event.button === 1) event.preventDefault(); }}
      onAuxClick={(event) => { if (event.button === 1 && item.folder && item.path) { setCascades([]); addPane(item.path, true); } }}
      onClick={(event) => { if (event.detail <= 1) activate(item, event); }}>
      {item.drive ? <DriveIcon small cloud={item.drive.cloud} /> : <NextIcon name={item.icon} size={15} />}
      <span className="fm-row-label">{item.label}</span>
      {itemMeta(item)}
      {browseButton(item, mark)}
      {canCascade && <NextIcon name="chevron-right" size={11} />}
    </button>;
  }

  function rowKeys(event: KeyboardEvent<HTMLElement>, row: HTMLElement): boolean {
    const level = Number(row.dataset.fmLevel);
    const key = row.dataset.fmKey;
    if (level > 0 && !cascades[level - 1]) return false;
    const column = level === 0 ? focusableRoot : cascadeItems(cascades[level - 1].source);
    const item = column.find((candidate) => candidate.key === key);
    if (!item) return false;
    const index = column.indexOf(item);
    const focusRow = (lvl: number, rowKey: string) => (rootRef.current?.querySelector<HTMLElement>(`[data-fm-level="${lvl}"][data-fm-key="${CSS.escape(rowKey)}"]`))?.focus();
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      const step = event.key === "ArrowDown" ? 1 : -1;
      for (let offset = 1; offset <= column.length; offset += 1) {
        const next = column[(index + step * offset + column.length * 2) % column.length];
        if (!next.disabled) { focusRow(level, next.key); break; }
      }
      return true;
    }
    if (event.key === "ArrowRight") {
      if (level === 0 && browsing && !item.group && active) { paneBodies.current.get(active.id)?.focus(); return true; }
      if (!item.group && !item.folder) return true;
      openCascade(level, item, row, 0);
      requestAnimationFrame(() => {
        const first = cascadeItems(item.group ? { group: item.group } : { path: item.path }).find((candidate) => !candidate.disabled);
        if (first) focusRow(level + 1, first.key);
      });
      return true;
    }
    if (event.key === "ArrowLeft" && level > 0) {
      setCascades((old) => old.slice(0, level));
      focusRow(level - 1, cascades[level - 1].owner);
      return true;
    }
    if (event.key === "Enter") {
      if (event.ctrlKey && item.folder && item.path) { setCascades([]); addPane(item.path, browsing); }
      else activate(item, { ctrlKey: false, metaKey: false });
      return true;
    }
    if (event.key === "Escape" && cascades.length) {
      const owner = cascades[Math.max(0, level - 1)]?.owner;
      setCascades((old) => old.slice(0, Math.max(0, level - 1)));
      if (level > 0 && owner) focusRow(level - 1, owner);
      return true;
    }
    return false;
  }

  function paneItems(pane: Pane): ListItem[] {
    const location = paneLocation(pane);
    const query = pane.query.trim().toLocaleLowerCase();
    if (location === HOME) {
      return [...places.map((place): ListItem => ({ key: place.path, label: place.name, path: place.path, folder: true, place })),
        ...drives.map((drive): ListItem => ({ key: drive.path, label: drive.name, path: drive.path, folder: true, drive }))]
        .filter((item) => item.label.toLocaleLowerCase().includes(query));
    }
    return browserSort(directories[location] ?? [], pane.options).filter((entry) => entry.name.toLocaleLowerCase().includes(query))
      .map((entry) => ({ key: entry.name, label: entry.name, path: joinPath(location, entry.name), folder: !!entry.folder, entry }));
  }
  function openListItem(pane: Pane, item: ListItem, split = false): void {
    if (item.folder) { if (split) addPane(item.path, true, pane.id); else navigatePane(pane.id, item.path); }
    else onNotice(`预览：用默认应用打开「${item.label}」`);
  }
  function editPath(pane: Pane): void {
    const location = paneLocation(pane);
    updatePane(pane.id, (old) => ({ ...old, editing: true, draft: location === HOME ? "此电脑" : location }));
  }
  function startFilter(pane: Pane, text = ""): void {
    updatePane(pane.id, (old) => ({ ...old, filtering: true, query: old.query + text, selected: undefined }));
    requestAnimationFrame(() => filterInputs.current.get(pane.id)?.focus());
  }
  function paneKeys(event: KeyboardEvent<HTMLElement>, pane: Pane): boolean {
    const location = paneLocation(pane);
    const items = paneItems(pane);
    const body = paneBodies.current.get(pane.id);
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "l") { editPath(pane); return true; }
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "f") { startFilter(pane); return true; }
    if (event.altKey && ["ArrowLeft", "ArrowRight", "ArrowUp"].includes(event.key)) {
      if (event.key === "ArrowLeft" && pane.index > 0) updatePane(pane.id, (old) => ({ ...old, index: old.index - 1, query: "", filtering: false, selected: undefined }));
      if (event.key === "ArrowRight" && pane.index < pane.history.length - 1) updatePane(pane.id, (old) => ({ ...old, index: old.index + 1, query: "", filtering: false, selected: undefined }));
      if (event.key === "ArrowUp" && location !== HOME) navigatePane(pane.id, parentPath(location));
      return true;
    }
    if (event.ctrlKey || event.metaKey || event.altKey) return false;
    if (event.target !== body) return false;
    if (location !== HOME && event.key === " ") {
      updatePane(pane.id, old => ({ ...old, options: { ...old.options, info: !old.options.info } }));
      return true;
    }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      if (!items.length) return true;
      const index = items.findIndex((item) => item.key === pane.selected);
      const next = items[Math.max(0, Math.min(items.length - 1, index < 0 ? 0 : index + (event.key === "ArrowDown" ? 1 : -1)))];
      updatePane(pane.id, (old) => ({ ...old, selected: next.key }));
      requestAnimationFrame(() => body?.querySelector(`[data-fm-entry="${CSS.escape(next.key)}"]`)?.scrollIntoView({ block: "nearest" }));
      return true;
    }
    if (event.key === "Enter") { const item = items.find((candidate) => candidate.key === pane.selected); if (item) openListItem(pane, item); return true; }
    if (event.key === "Backspace") { if (location !== HOME) navigatePane(pane.id, parentPath(location)); return true; }
    if (toggle && event.key === "ArrowLeft") {
      const current = owner ?? focusableRoot.find((item) => item.folder);
      if (current) rootRows.current.get(current.key)?.focus();
      return true;
    }
    if (toggle && event.key === "Escape" && pane.query) { updatePane(pane.id, (old) => ({ ...old, query: "", filtering: false })); return true; }
    if (event.key.length === 1 && event.key !== " " && !event.nativeEvent.isComposing) { startFilter(pane, event.key); return true; }
    return false;
  }

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>): void {
    if (event.defaultPrevented || event.nativeEvent.isComposing || event.key === "Process" || event.keyCode === 229) return;
    const target = event.target as HTMLElement;
    const paneElement = target.closest<HTMLElement>("[data-fm-pane]");
    const pane = paneElement ? panes.find((candidate) => candidate.id === paneElement.dataset.fmPane) : undefined;
    if (workspace && active && event.ctrlKey && !event.altKey && !event.shiftKey && event.key.toLowerCase() === "w") {
      event.preventDefault(); event.stopPropagation();
      closePane((pane ?? active).id);
      return;
    }
    const row = target.closest<HTMLElement>("[data-fm-level]");
    const handled = pane ? paneKeys(event, pane) : row ? rowKeys(event, row) : false;
    if (handled) { event.preventDefault(); event.stopPropagation(); return; }
    if (event.key === "Escape" && !event.shiftKey && !event.ctrlKey && !event.altKey && !event.metaKey) {
      event.preventDefault(); event.stopPropagation();
      if (moreMenu) setMoreMenu(undefined);
      else if (cascades.length) setCascades([]);
      else if (toggle && browsing) closeAllPanes(owner?.key);
      else onDismiss();
    }
  }

  function crumbs(pane: Pane): JSX.Element {
    const location = paneLocation(pane);
    const parts = location === HOME ? [] : location.replace(/\\$/, "").split("\\").map((part, index, all) => ({
      label: part, path: index === 0 ? `${part}\\` : all.slice(0, index + 1).join("\\")
    }));
    const shown = parts.length > 3 ? [parts[0], null, ...parts.slice(-2)] : parts;
    return <nav className="fm-crumbs" aria-label="当前位置" onDoubleClick={(event) => { if (event.target === event.currentTarget) editPath(pane); }}>
      <button type="button" className="fm-crumb fm-crumb-home" title="此电脑" aria-label="此电脑" onClick={() => navigatePane(pane.id, HOME)}><NextIcon name="desktop" size={14} />{location === HOME && <span>此电脑</span>}</button>
      {shown.map((crumb, index) => <span className="fm-crumb-pair" key={crumb?.path ?? `gap-${index}`}><NextIcon name="chevron-right" size={10} />
        {crumb ? <button type="button" className="fm-crumb" title={crumb.path} onClick={() => crumb.path === location ? editPath(pane) : navigatePane(pane.id, crumb.path)}>{crumb.label}</button>
          : <button type="button" className="fm-crumb" title="输入路径（Ctrl+L）" onClick={() => editPath(pane)}>…</button>}
      </span>)}
    </nav>;
  }
  function renderPane(pane: Pane): JSX.Element {
    const location = paneLocation(pane);
    const isHome = location === HOME;
    const items = paneItems(pane);
    const error = isHome ? undefined : errorMessages[location] ?? (directories[location] ? undefined : "这个路径不在演示目录中，或当前不可访问。");
    const selected = items.find((item) => item.key === pane.selected);
    const actionTarget = selected?.folder ? selected : isHome ? undefined : { label: locationName(location), path: location };
    const inMenu = customDirs.some((path) => path.toLowerCase() === location.toLowerCase());
    const options = pane.options;
    const change = (next: BrowserOptions) => updatePane(pane.id, old => ({ ...old, options: next }));
    const detail = !isHome && options.view === "details";
    const isActive = panes.length > 1 && pane.id === active?.id;
    return <section key={pane.id} className={`fm-pane${isActive ? " is-active" : ""}`} data-fm-pane={pane.id} aria-label={`浏览栏：${locationName(location)}`}
      onPointerDownCapture={() => setActivePane(pane.id)} onFocusCapture={() => setActivePane(pane.id)}>
      <header className="fm-pane-header">
        <div className="fm-nav">
          <button type="button" disabled={pane.index === 0} title="后退（Alt+←）" aria-label="后退" onClick={() => updatePane(pane.id, (old) => ({ ...old, index: old.index - 1, query: "", filtering: false, selected: undefined }))}><NextIcon name="chevron-left" size={14} /></button>
          <button type="button" disabled={pane.index >= pane.history.length - 1} title="前进（Alt+→）" aria-label="前进" onClick={() => updatePane(pane.id, (old) => ({ ...old, index: old.index + 1, query: "", filtering: false, selected: undefined }))}><NextIcon name="chevron-right" size={14} /></button>
          <button type="button" aria-label="刷新" title="刷新" onClick={() => { paneBodies.current.get(pane.id)?.scrollTo(0, 0); updatePane(pane.id, old => ({ ...old, selected: undefined })); }}><NextIcon name="refresh" size={15} /></button>
          <button type="button" className="fe-toggle" aria-label="切换侧栏" onClick={event => change(toggleSidebar(event.currentTarget.closest<HTMLElement>(".fm-pane")!, options))}><NextIcon name="layout-sidebar" size={15} /></button>
        </div>
        <label className="fm-filter"><NextIcon name="search" size={13} />
          <input aria-label="筛选当前文件夹" placeholder="筛选当前目录  (Ctrl+F)" value={pane.query} autoFocus={pane.filtering} ref={(element) => { if (element) filterInputs.current.set(pane.id, element); else filterInputs.current.delete(pane.id); }}
            onChange={(event) => updatePane(pane.id, (old) => ({ ...old, query: event.target.value, selected: undefined }))}
            onBlur={() => { if (!pane.query) updatePane(pane.id, (old) => ({ ...old, filtering: false })); }}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing || event.keyCode === 229) return;
              if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); updatePane(pane.id, (old) => ({ ...old, query: "", filtering: false })); paneBodies.current.get(pane.id)?.focus(); }
              if (event.key === "ArrowDown" || event.key === "Enter") { event.preventDefault(); event.stopPropagation(); if (items[0]) updatePane(pane.id, (old) => ({ ...old, selected: old.selected ?? items[0].key })); paneBodies.current.get(pane.id)?.focus(); }
            }} />
          {pane.query && <button type="button" aria-label="清除筛选" onMouseDown={(event) => event.preventDefault()} onClick={() => updatePane(pane.id, (old) => ({ ...old, query: "", filtering: false }))}><NextIcon name="close" size={11} /></button>}
        </label>
        {panes.length < 2 && <button type="button" className="fm-tool" disabled={!canSplit} title={canSplit ? "并排打开（Ctrl+单击文件夹）" : "窗口太窄，无法并排"} aria-label="并排打开"
          onClick={() => addPane(location, true)}><NextIcon name="open-panel" size={14} /></button>}
        <button type="button" className="fm-tool" data-fm-more-toggle title="更多" aria-label="更多" aria-haspopup="menu" aria-expanded={moreMenu === pane.id} onClick={() => setMoreMenu(moreMenu === pane.id ? undefined : pane.id)}><NextIcon name="more" size={14} /></button>
        {(toggle || panes.length > 1) && <button type="button" className="fm-tool" title="关闭浏览栏" aria-label="关闭浏览栏" onClick={() => closePane(pane.id)}><NextIcon name="close" size={13} /></button>}
        {moreMenu === pane.id && <div className="fm-more" role="menu" aria-label="浏览栏更多操作">
          <button type="button" role="menuitem" disabled={isHome} onClick={() => { onNotice(`预览：复制路径 ${location}`); setMoreMenu(undefined); }}><NextIcon name="copy" size={14} /><span>复制路径</span></button>
          <button type="button" role="menuitem" disabled={isHome} onClick={() => {
            setCustomDirs((old) => inMenu ? old.filter((path) => path.toLowerCase() !== location.toLowerCase()) : [...old, location]);
            onNotice(inMenu ? `预览：已从文件菜单移除「${locationName(location)}」` : `预览：已加入文件菜单「${locationName(location)}」，左列立即更新`); setMoreMenu(undefined);
          }}><NextIcon name={inMenu ? "delete" : "star"} size={14} /><span>{inMenu ? "从文件菜单移除" : "加入文件菜单"}</span></button>
        </div>}
      </header>
      <div className="fe-body">
        <BrowserSidebar location={location} history={pane.history.slice(0, pane.index)} options={options} navigate={path => navigatePane(pane.id, path)} />
        <div className="fe-sheet">
          <div className="fe-navigation">
            <button type="button" className="fm-tool" disabled={isHome} title="上一级（Alt+↑）" aria-label="上一级" onClick={() => navigatePane(pane.id, parentPath(location))}><NextIcon name="arrow-up" size={15} /></button>
        {pane.editing ? <input className="fm-path-input" aria-label="文件夹路径" value={pane.draft} autoFocus onFocus={(event) => event.currentTarget.select()}
          onChange={(event) => updatePane(pane.id, (old) => ({ ...old, draft: event.target.value }))}
          onBlur={() => updatePane(pane.id, (old) => ({ ...old, editing: false }))}
          onKeyDown={(event) => {
            if (event.nativeEvent.isComposing || event.keyCode === 229) return;
            if (event.key === "Enter") { event.preventDefault(); event.stopPropagation(); navigatePane(pane.id, pane.draft); }
            if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); updatePane(pane.id, (old) => ({ ...old, editing: false })); paneBodies.current.get(pane.id)?.focus(); }
          }} /> : crumbs(pane)}
            {!isHome && <BrowserTools options={options} change={change} />}
          </div>
          <div className="fe-content">
      <div className={`fm-pane-body${detail ? " is-detail" : !isHome && options.view === "grid" ? " is-grid" : ""}`} tabIndex={0} role="listbox" aria-label={`${locationName(location)}中的项目`}
        aria-activedescendant={selected ? `${pane.id}-${selected.key}` : undefined}
        ref={(element) => { if (element) paneBodies.current.set(pane.id, element); else paneBodies.current.delete(pane.id); }}>
        {error ? <div className="fm-state"><NextIcon name="folder-closed" size={30} /><strong>{location === "G:\\" ? "云端磁盘暂不可用" : "无法访问此位置"}</strong><p>{error}</p>
          <div><button type="button" onClick={() => navigatePane(pane.id, parentPath(location))}>返回上一级</button><button type="button" onClick={() => onNotice("预览：已重新尝试，此位置仍暂不可用")}><NextIcon name="refresh" size={13} />重试</button></div></div>
          : isHome ? <>
            {items.some((item) => item.place) && <div className="fm-section">常用位置</div>}
            {items.filter((item) => item.place).map((item) => <div key={item.key} id={`${pane.id}-${item.key}`} role="option" aria-selected={pane.selected === item.key} data-fm-entry={item.key}
              className={`fm-entry fm-entry--place${pane.selected === item.key ? " is-selected" : ""}`} onClick={(event) => openListItem(pane, item, event.ctrlKey || event.metaKey)}>
              <NextIcon name={item.place!.icon} size={16} /><span className="fm-entry-name">{item.label}</span><span className="fm-entry-meta">{item.place!.detail}</span></div>)}
            {items.some((item) => item.drive) && <div className="fm-section">设备和驱动器</div>}
            {items.filter((item) => item.drive).map((item) => { const drive = item.drive!; return <div key={item.key} id={`${pane.id}-${item.key}`} role="option" aria-selected={pane.selected === item.key} data-fm-entry={item.key}
              className={`fm-entry fm-entry--drive${pane.selected === item.key ? " is-selected" : ""}`} onClick={(event) => openListItem(pane, item, event.ctrlKey || event.metaKey)}>
              <DriveIcon system={drive.system} cloud={drive.cloud} small /><span className="fm-drive-text"><span className="fm-entry-name">{item.label}</span>
                {drive.used != null ? <span className="fm-drive-capacity"><span className={`fm-capacity${drive.used >= 0.9 ? " is-low" : ""}`} role="meter" aria-label={`${drive.name}已用空间`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(drive.used * 100)}><i style={{ width: `${drive.used * 100}%` }} /></span><span>{drive.free} 可用，共 {drive.total}</span></span>
                  : <span className="fm-drive-capacity"><span>未读取容量</span></span>}</span></div>; })}
            {!items.length && <div className="fm-state is-inline"><p>没有匹配的位置</p></div>}
          </> : <>
            {detail && <div className="fm-columns"><BrowserColumns options={options} change={change} /></div>}
            {items.map((item) => <div key={item.key} id={`${pane.id}-${item.key}`} role="option" aria-selected={pane.selected === item.key} data-fm-entry={item.key} title={item.label}
              className={`fm-entry${item.folder ? " is-folder" : ""}${pane.selected === item.key ? " is-selected" : ""}`}
              onClick={(event) => { if (event.ctrlKey || event.metaKey) { if (item.folder) openListItem(pane, item, true); } else updatePane(pane.id, (old) => ({ ...old, selected: item.key })); paneBodies.current.get(pane.id)?.focus({ preventScroll: true }); }}
              onDoubleClick={() => openListItem(pane, item)}>
              <NextIcon name={item.folder ? "folder-closed" : item.entry?.icon ?? "file"} size={16} /><span className="fm-entry-name">{item.label}</span>
              {detail ? <><span className="fm-entry-meta">{item.entry?.modified}</span><span className="fm-entry-meta">{item.entry?.kind}</span><span className="fm-entry-meta is-size">{item.entry?.size ?? "—"}</span></>
                : <span className="fm-entry-meta">{item.folder ? "" : item.entry?.size}</span>}
            </div>)}
            {!items.length && <div className="fm-state"><NextIcon name={pane.query ? "search" : "folder-open"} size={28} /><strong>{pane.query ? "没有匹配的项目" : "此文件夹为空"}</strong><p>{pane.query ? "只筛选当前文件夹的名称，不搜索子文件夹。" : "可以从左侧换一个位置。"}</p>{pane.query && <div><button type="button" onClick={() => updatePane(pane.id, (old) => ({ ...old, query: "", filtering: false }))}>清除筛选</button></div>}</div>}
          </>}
      </div>
      {!isHome && options.info && <BrowserInfo location={location} entry={selected?.entry} close={() => change({ ...options, info: false })} />}
      </div>
      <footer className="fm-pane-footer">
        <span>{error ? "位置不可用" : `${items.length} 项`}{selected && !error ? " · 已选 1 项" : ""}</span>
        <button type="button" className="fm-go" disabled={!actionTarget || !!error} title={`${route.verb} · 目标 ${route.window}`}
          onClick={() => { if (!actionTarget) return; onNotice(`预览：${route.verb}「${actionTarget.label}」 · 目标 ${route.window}`); onDismiss(); }}>
          <NextIcon name="folder-open" size={13} /><span>{route.verb}{actionTarget ? `「${actionTarget.label}」` : ""}</span>
        </button>
      </footer>
      </div>
      </div>
    </section>;
  }

  const hint = toggle && browsing ? <>{owner ? ownerExact ? <>再点「{owner.label}」收起</> : <>点「{owner.label}」回到该文件夹，再点收起</> : "单击空白处收起"}<i>·</i>单击其它位置 切换<i>·</i>Ctrl+单击 并排<i>·</i>Esc 收起浏览栏</>
    : toggle && !clickBrowses ? <>单击 {route.verb}<i>·</i>悬停 展开<i>·</i><NextIcon name="open-panel" size={11} /> 打开浏览栏，再点收起</>
    : browsing ? <>单击 在浏览栏打开<i>·</i>Ctrl+单击 并排<i>·</i>底部按钮 {route.verb}</>
    : clickBrowses ? <>单击 在浏览栏打开<i>·</i>悬停 展开</>
    : <>单击 {route.verb}<i>·</i>悬停 展开<i>·</i><NextIcon name="open-panel" size={11} /> 在浏览栏打开</>;
  const columnMax = stageSize.height - TOP - BOTTOM;
  return <div className={workspace ? "fm-layer is-browsing" : "fm-layer"} ref={rootRef} hidden={!visible} aria-hidden={!visible} onKeyDown={onKeyDown}
    style={{ "--fm-font": `${settings.menuFontSize}px` } as CSSProperties}>
    {hintAt && <div className="fm-hint" style={hintAt}>
      <span className="fm-target" title={`菜单打开时的目标窗口：${route.window}`}><NextIcon name={target === "dialog" ? "file" : target === "explorer" ? "folder-open" : "all"} size={11} />{route.window}</span>{hint}
    </div>}
    <div className="fm-root" role="menu" aria-label="文件菜单" style={{ left: rootLeft, top: TOP, width: rootWidth, maxHeight: columnMax }}
      onPointerEnter={cancelTimers} onPointerLeave={scheduleClose} onScroll={toggle ? () => setRootScroll((old) => old + 1) : undefined}>
      {rootItems.map((item, index) => item ? menuRow(item, 0) : <div key={`sep-${index}`} className="fm-sep" />)}
    </div>
    {cascades.map((cascade, level) => {
      const items = cascadeItems(cascade.source);
      const height = Math.min(columnMax, items.length * rowHeight + 10);
      const left = Math.min(paneLeft - GAP + 4 + level * (CASCADE_WIDTH + 4), stageSize.width - CASCADE_WIDTH - 12);
      const top = Math.max(TOP - 6, Math.min(cascade.top - 5, stageSize.height - BOTTOM - height));
      return <div key={`${level}-${cascade.owner}`} className="fm-root fm-cascade" role="menu" aria-label={cascade.source.path ? locationName(cascade.source.path) : cascade.source.group === "opened" ? "打开的文件夹" : "最近使用的文件"}
        style={{ left, top, width: CASCADE_WIDTH, maxHeight: columnMax }} onPointerEnter={cancelTimers} onPointerLeave={scheduleClose}>
        {items.map((item) => menuRow(item, level + 1))}
      </div>;
    })}
    {toggle && browsing && bridgeTop != null && <div className={`fm-bridge${ownerExact ? "" : " is-ancestor"}`} aria-hidden
      style={{ left: rootLeft + rootWidth - 6, top: bridgeTop, width: GAP + 7, height: rowHeight }} />}
    {workspace && <div className="fm-backdrop" onPointerDown={event => { if (event.target === event.currentTarget) onDismiss(); }}>
      <section className="fm-workspace" role="dialog" aria-modal="true" aria-label="文件浏览"
        style={{ maxWidth: panes.length > 1 && !stacked ? 1280 : 960 }}>
        <header className="fm-workspace-bar">
          <button type="button" onClick={() => closeAllPanes(returnRow.current)}><NextIcon name="chevron-left" size={15} />返回文件菜单</button>
          <span>{target === "dialog" ? "文件对话框" : target === "explorer" ? "资源管理器" : "文件浏览"} · {route.window}</span>
          {availableWidth > 690 && (canSplit || panes.length > 1) && <small>{panes.length > 1 ? "Ctrl+W 关闭当前栏" : "Ctrl+单击文件夹并排浏览"}</small>}
          <button type="button" aria-label="关闭超级菜单" onClick={onDismiss}>关闭<small>Esc</small><NextIcon name="close" size={14} /></button>
        </header>
        <div className={stacked ? "fm-panes is-stacked" : "fm-panes"}>{panes.map(renderPane)}</div>
      </section>
    </div>}
    {toggle && browsing && <div className="fm-panes" style={{ left: paneLeft, top: TOP, right: 12, bottom: BOTTOM }}
      onPointerEnter={() => { if (cascades.length) scheduleClose(); }}>
      {panes.map(renderPane)}
    </div>}
  </div>;
}
