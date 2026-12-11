import { useEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type MouseEvent as ReactMouseEvent, type MutableRefObject } from "react";
import { NextIcon } from "./GpuiAlignmentNextStage";
import { DriveIcon, locationName } from "./GpuiAlignmentFileExplorerStage";
import { BOTTOM, DEFAULT_CUSTOM, GAP, HOVER_CLOSE_MS, HOVER_OPEN_MS, TARGETS, TOP, cascadeItems, fileMenuRootItems, itemMeta, leaf, type FileMenuTarget, type MenuItem } from "./GpuiAlignmentFileMenuNext";
import type { SuperMenuSettings } from "./GpuiAlignmentSuperMenuSettings";
import "./GpuiAlignmentFileMenuFlows.css";

// 2026-10-28 proposals for opening and closing folders in the file menu.
// Both split a folder row into "name = go there" and "arrow = look inside",
// so one click means the same thing whether or not anything is open, and the
// arrow that opened a folder is also the one that closes it. Fixed samples only.

type Props = {
  visible: boolean;
  settings: SuperMenuSettings;
  target: FileMenuTarget;
  stageSize: { width: number; height: number };
  keyHandler: MutableRefObject<((event: KeyboardEvent<HTMLElement>) => boolean) | null>;
  onNotice: (message: string) => void;
  onDismiss: () => void;
  hintAt: CSSProperties | null;
};
type Source = { group?: "opened" | "recent"; path?: string };
type Pin = { owner: string; source: Source; label: string };
type Peek = Pin & { anchor: number };
type Modifiers = { ctrlKey: boolean; metaKey: boolean };

const COLUMN_WIDTH = 240;
const SPINE_WIDTH = 34;
const COLUMN_GAP = 6;
const INDENT = 14;
const SHORT_VERB: Record<FileMenuTarget, string> = { dialog: "定位", explorer: "转到", other: "打开" };

function sourceOf(item: MenuItem): Source | undefined {
  return item.group ? { group: item.group } : item.folder && item.path ? { path: item.path } : undefined;
}
function sourceKey(source: Source): string { return source.group ? `group:${source.group}` : `path:${source.path!.toLowerCase()}`; }
function rootWidthFor(settings: SuperMenuSettings, stageWidth: number): number {
  return Math.min(settings.menuMaxWidth, Math.max(200, Math.round(stageWidth * 0.3)));
}
function rowHeightFor(settings: SuperMenuSettings): number { return Math.max(28, Math.round(settings.menuFontSize * 1.25 + 10)); }
function rowIcon(item: MenuItem, open = false): JSX.Element {
  if (item.drive) return <DriveIcon small cloud={item.drive.cloud} />;
  return <NextIcon name={item.folder && open ? "folder-open" : item.icon} size={15} />;
}
/** Type-ahead: the next enabled row after `from` whose name starts with `key`. */
function typeAhead(rows: HTMLElement[], from: HTMLElement, key: string): HTMLElement | undefined {
  const start = rows.indexOf(from);
  const wanted = key.toLocaleLowerCase();
  for (let offset = 1; offset <= rows.length; offset += 1) {
    const row = rows[(start + offset) % rows.length];
    if (!(row as HTMLButtonElement).disabled && (row.dataset.fmxLabel ?? "").toLocaleLowerCase().startsWith(wanted)) return row;
  }
  return undefined;
}

/** Shared "go there" routing: the same verbs as the confirmed menu. */
function useGo(target: FileMenuTarget, onNotice: (message: string) => void, onDismiss: () => void) {
  const route = TARGETS[target];
  return (item: MenuItem, event: Modifiers): void => {
    const keep = event.ctrlKey || event.metaKey;
    const tail = keep ? "；Ctrl：菜单保持打开" : "，菜单收起";
    if (item.file && item.path) onNotice(`预览：用默认应用打开「${leaf(item.path)}」${tail}`);
    else if (item.source === "opened" && item.path) onNotice(`预览：切换到已打开的「${locationName(item.path)}」窗口${tail}`);
    else if (item.path) onNotice(`预览：${route.verb}「${locationName(item.path)}」 · 目标 ${route.window}${tail}`);
    else return;
    if (!keep) onDismiss();
  };
}
function TargetChip({ target }: { target: FileMenuTarget }): JSX.Element {
  const route = TARGETS[target];
  return <span className="fm-target" title={`菜单打开时的目标窗口：${route.window}`}>
    <NextIcon name={target === "dialog" ? "file" : target === "explorer" ? "folder-open" : "all"} size={11} />{route.window}</span>;
}
function actionNotice(item: MenuItem): string | undefined {
  if (item.action === "add") return "预览：选择文件夹并加入文件菜单（菜单保持打开）";
  if (item.action === "add-opened") return "预览：把已打开的资源管理器文件夹加入文件菜单";
  return undefined;
}

/**
 * Proposal B: hover peeks like the menu always did; the arrow pins the peek
 * into a docked column, and the same arrow (or Esc, one column at a time)
 * folds it again. Clicking a name always goes there.
 */
export function GpuiAlignmentFileMenuPin({ visible, settings, target, stageSize, keyHandler, onNotice, onDismiss, hintAt }: Props): JSX.Element {
  const [pins, setPins] = useState<Pin[]>([]);
  const [peeks, setPeeks] = useState<Peek[]>([]);
  const layerRef = useRef<HTMLDivElement>(null);
  const openTimer = useRef<ReturnType<typeof setTimeout>>();
  const closeTimer = useRef<ReturnType<typeof setTimeout>>();
  const foldAll = useRef<() => void>();
  const go = useGo(target, onNotice, onDismiss);
  const route = TARGETS[target];
  const clickBrowses = target !== "dialog" && settings.preferInternalBrowser;
  const rootItems = fileMenuRootItems(DEFAULT_CUSTOM, settings.expandOpenedFolder);
  const focusableRoot = rootItems.filter((item): item is MenuItem => !!item);
  const rootWidth = rootWidthFor(settings, stageSize.width);
  const rowHeight = rowHeightFor(settings);
  const rootLeft = 12;
  const stripLeft = rootLeft + rootWidth + GAP;
  const columnMax = stageSize.height - TOP - BOTTOM;
  const columns = [...pins.map((pin) => ({ ...pin, pinned: true, anchor: TOP })), ...peeks.map((peek) => ({ ...peek, pinned: false }))];

  // Older pinned columns fold into narrow spines before anything overflows.
  const available = stageSize.width - stripLeft - 12;
  let spines = 0;
  while (spines < pins.length - 1 && (columns.length - spines) * (COLUMN_WIDTH + COLUMN_GAP) + spines * (SPINE_WIDTH + COLUMN_GAP) > available) spines += 1;
  let nextLeft = stripLeft;
  const frames = columns.map((column, index) => {
    const spine = index < spines;
    const width = spine ? SPINE_WIDTH : COLUMN_WIDTH;
    const left = Math.min(nextLeft, stageSize.width - width - 12);
    nextLeft += width + COLUMN_GAP;
    if (column.pinned) return { left, top: TOP, width, height: columnMax, spine };
    const height = Math.min(columnMax, cascadeItems(column.source).length * rowHeight + 10);
    return { left, top: Math.max(TOP - 6, Math.min(column.anchor - 5, stageSize.height - BOTTOM - height)), width, height, spine };
  });
  foldAll.current = () => { setPeeks([]); setPins([]); };

  useEffect(() => () => { clearTimeout(openTimer.current); clearTimeout(closeTimer.current); }, []);
  useEffect(() => {
    if (visible) return;
    // Pinned columns survive the menu hiding, like the docked browser did.
    setPeeks([]);
    if (layerRef.current?.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
  }, [visible]);
  useEffect(() => {
    if (!visible || (!peeks.length && !pins.length)) return;
    const close = (event: PointerEvent) => {
      if (!(event.target instanceof Element)) return;
      if (event.target.matches("[data-gpui-alignment-stage]")) { foldAll.current?.(); return; }
      if (!event.target.closest(".fm-root")) setPeeks([]);
    };
    window.addEventListener("pointerdown", close, true);
    return () => window.removeEventListener("pointerdown", close, true);
  }, [visible, peeks.length, pins.length]);
  useEffect(() => {
    keyHandler.current = (event) => {
      if (!visible || (event.target instanceof Node && layerRef.current?.contains(event.target))) return false;
      if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return false;
      focusRow(0, (event.key === "ArrowDown" ? focusableRoot[0] : focusableRoot[focusableRoot.length - 1]).key);
      return true;
    };
    return () => { keyHandler.current = null; };
  });

  function cancelTimers(): void { clearTimeout(openTimer.current); clearTimeout(closeTimer.current); }
  function scheduleClose(): void { clearTimeout(closeTimer.current); closeTimer.current = setTimeout(() => setPeeks([]), HOVER_CLOSE_MS); }
  function columnItems(column: number): MenuItem[] { return column === 0 ? focusableRoot : columns[column - 1] ? cascadeItems(columns[column - 1].source) : []; }
  function focusRow(column: number, key: string): void {
    layerRef.current?.querySelector<HTMLElement>(`[data-fmx-col="${column}"][data-fmx-key="${CSS.escape(key)}"]`)?.focus({ preventScroll: false });
  }
  function anchorOf(row: HTMLElement): number {
    return row.getBoundingClientRect().top - (layerRef.current?.getBoundingClientRect().top ?? 0);
  }

  function hover(item: MenuItem, column: number, row: HTMLElement): void {
    cancelTimers();
    // A column whose next column is pinned is a browsing column now: hovering
    // there never replaces what was pinned.
    if (column < pins.length) return;
    const level = column - pins.length;
    const source = sourceOf(item);
    if (source && peeks[level]?.owner === item.key) return;
    const apply = () => setPeeks((old) => {
      const kept = old.slice(0, level);
      return source ? [...kept, { owner: item.key, source, label: item.label, anchor: anchorOf(row) }] : kept;
    });
    openTimer.current = setTimeout(apply, source && peeks.length > level ? 90 : HOVER_OPEN_MS);
  }
  /** The arrow both pins and folds; pinning a peek keeps its whole chain. */
  function togglePin(item: MenuItem, column: number): void {
    cancelTimers();
    const source = sourceOf(item);
    if (!source) return;
    const pin = { owner: item.key, source, label: item.label };
    if (column <= pins.length) {
      setPins(pins[column]?.owner === item.key ? pins.slice(0, column) : [...pins.slice(0, column), pin]);
    } else {
      setPins([...pins, ...peeks.slice(0, column - pins.length).map(({ owner, source: chain, label }) => ({ owner, source: chain, label })), pin]);
    }
    setPeeks([]);
  }
  function activate(item: MenuItem, column: number, event: Modifiers): void {
    cancelTimers();
    if (item.disabled) return;
    const notice = actionNotice(item);
    if (notice) { onNotice(notice); return; }
    if (item.group || (item.folder && clickBrowses && !(event.ctrlKey || event.metaKey))) { togglePin(item, column); return; }
    setPeeks([]);
    go(item, event);
  }

  function row(item: MenuItem, column: number): JSX.Element {
    const next = columns[column];
    const owns = next?.owner === item.key;
    const pinned = owns && next.pinned;
    const source = sourceOf(item);
    return <button type="button" key={item.key} role="menuitem" className={`fm-row fmx-row${owns ? pinned ? " is-pinned" : " is-open" : ""}${item.drive ? " is-drive" : ""}`}
      style={{ minHeight: rowHeight }} disabled={item.disabled} aria-haspopup={source ? "menu" : undefined} aria-expanded={source ? owns : undefined}
      title={item.path ?? item.label} data-fmx-col={column} data-fmx-key={item.key} data-fmx-label={item.label}
      onPointerEnter={(event) => hover(item, column, event.currentTarget)}
      onMouseDown={(event) => { if (event.button === 1) event.preventDefault(); }}
      onAuxClick={(event) => { if (event.button === 1 && source) togglePin(item, column); }}
      onClick={(event) => { if (event.detail <= 1) activate(item, column, event); }}>
      {rowIcon(item, pinned)}
      <span className="fm-row-label">{item.label}</span>
      {itemMeta(item)}
      {source && <span role="button" tabIndex={-1} className={`fmx-pin${pinned ? " is-on" : ""}`} aria-pressed={pinned}
        title={pinned ? "收起（再点一次 · Space）" : "钉住展开（Space）"} aria-label={pinned ? `收起 ${item.label}` : `钉住展开 ${item.label}`}
        onPointerDown={(event) => event.stopPropagation()} onMouseDown={(event) => event.preventDefault()}
        onClick={(event) => { event.stopPropagation(); togglePin(item, column); }}><NextIcon name="chevron-right" size={11} /></span>}
    </button>;
  }

  function rowKeys(event: KeyboardEvent<HTMLElement>, element: HTMLElement): boolean {
    const column = Number(element.dataset.fmxCol);
    const items = columnItems(column);
    const item = items.find((candidate) => candidate.key === element.dataset.fmxKey);
    if (!item) return false;
    const index = items.indexOf(item);
    const source = sourceOf(item);
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      const step = event.key === "ArrowDown" ? 1 : -1;
      for (let offset = 1; offset <= items.length; offset += 1) {
        const next = items[(index + step * offset + items.length * 2) % items.length];
        if (!next.disabled) { focusRow(column, next.key); break; }
      }
      return true;
    }
    if (event.key === "ArrowRight") {
      if (!source) return true;
      if (!(columns[column]?.owner === item.key && columns[column].pinned)) togglePin(item, column);
      requestAnimationFrame(() => { const first = cascadeItems(source).find((candidate) => !candidate.disabled); if (first) focusRow(column + 1, first.key); });
      return true;
    }
    if (event.key === "ArrowLeft") {
      if (column === 0) return true;
      const parent = columns[column - 1];
      if (!parent.pinned) setPeeks((old) => old.slice(0, column - 1 - pins.length));
      focusRow(column - 1, parent.owner);
      return true;
    }
    if (event.key === " ") { if (source) togglePin(item, column); return true; }
    if (event.key === "Enter") { activate(item, column, event); return true; }
    if (event.key.length === 1 && !event.ctrlKey && !event.altKey && !event.metaKey) {
      const rows = [...(layerRef.current?.querySelectorAll<HTMLElement>(`[data-fmx-col="${column}"]`) ?? [])];
      typeAhead(rows, element, event.key)?.focus();
      return true;
    }
    return false;
  }
  function onKeyDown(event: KeyboardEvent<HTMLDivElement>): void {
    if (event.defaultPrevented || event.nativeEvent.isComposing || event.key === "Process" || event.keyCode === 229) return;
    const element = (event.target as HTMLElement).closest<HTMLElement>("[data-fmx-col]");
    if (element && rowKeys(event, element)) { event.preventDefault(); event.stopPropagation(); return; }
    if (event.key !== "Escape" || event.shiftKey || event.ctrlKey || event.altKey || event.metaKey) return;
    // Esc folds the most recent thing first: a peek, then one pinned column.
    event.preventDefault(); event.stopPropagation();
    if (peeks.length) { setPeeks([]); focusRow(pins.length, peeks[0].owner); }
    else if (pins.length) { const last = pins[pins.length - 1]; setPins(pins.slice(0, -1)); focusRow(pins.length - 1, last.owner); }
    else onDismiss();
  }

  const hint = pins.length ? <>单击名称 {route.verb}<i>·</i><Chevron /> 钉住／再点收起<i>·</i>Esc 逐列收起<i>·</i>单击空白处 全部收起</>
    : clickBrowses ? <>单击 钉住展开，再点收起<i>·</i>悬停 看一眼<i>·</i>Ctrl+单击 {route.verb}</>
    : <>单击 {route.verb}<i>·</i>悬停 看一眼<i>·</i>点 <Chevron /> 钉住，再点收起</>;
  return <div className="fm-layer fmx-layer" ref={layerRef} hidden={!visible} aria-hidden={!visible} onKeyDown={onKeyDown}
    style={{ "--fm-font": `${settings.menuFontSize}px` } as CSSProperties}>
    {hintAt && <div className="fm-hint" style={hintAt}><TargetChip target={target} />{hint}</div>}
    <div className={`fm-root fmx-root${pins.length ? " is-browsing" : ""}`} role="menu" aria-label="文件菜单"
      style={{ left: rootLeft, top: TOP, width: rootWidth, maxHeight: columnMax, height: pins.length ? columnMax : undefined }}
      onPointerEnter={cancelTimers} onPointerLeave={scheduleClose}>
      {rootItems.map((item, index) => item ? row(item, 0) : <div key={`sep-${index}`} className="fm-sep" />)}
    </div>
    {columns.map((column, index) => {
      const frame = frames[index];
      const items = cascadeItems(column.source);
      const style: CSSProperties = { left: frame.left, top: frame.top, width: frame.width, height: frame.height, maxHeight: columnMax };
      const label = column.source.path ? locationName(column.source.path) : column.label;
      if (frame.spine) {
        return <button type="button" key={sourceKey(column.source)} className="fm-root fmx-col fmx-spine" style={style} title={`回到「${label}」`} aria-label={`回到 ${label}`}
          onPointerEnter={cancelTimers} onClick={() => { setPins(pins.slice(0, index + 1)); setPeeks([]); }}>
          <NextIcon name="folder-open" size={13} /><span>{label}</span>
        </button>;
      }
      if (!column.pinned) {
        return <div key={sourceKey(column.source)} className="fm-root fmx-col fm-cascade" role="menu" aria-label={label} style={style}
          onPointerEnter={cancelTimers} onPointerLeave={scheduleClose}>
          {items.map((item) => row(item, index + 1))}
        </div>;
      }
      const folder = column.source.path ? { key: `go:${column.source.path}`, icon: "folder-closed", label, path: column.source.path, folder: true } satisfies MenuItem : undefined;
      return <section key={sourceKey(column.source)} className="fm-root fmx-col is-pinned" role="menu" aria-label={`已钉住：${label}`} style={style}
        onPointerEnter={cancelTimers} onPointerLeave={scheduleClose}>
        <header className="fmx-col-header">
          <NextIcon name={column.source.group === "recent" ? "list" : "folder-open"} size={14} />
          <span className="fmx-col-title" title={column.source.path ?? label}>{label}</span>
          <span className="fmx-col-count">{items.filter((item) => !item.disabled).length}</span>
          {folder && <button type="button" className="fmx-col-go" title={`${route.verb}「${label}」 · 目标 ${route.window}`} onClick={(event: ReactMouseEvent) => { setPeeks([]); go(folder, event); }}>{SHORT_VERB[target]}</button>}
          <button type="button" className="fmx-col-close" title="收起此列（Esc）" aria-label={`收起 ${label}`}
            onClick={() => { setPins(pins.slice(0, index)); setPeeks([]); requestAnimationFrame(() => focusRow(index, column.owner)); }}><NextIcon name="close" size={11} /></button>
        </header>
        <div className="fmx-col-body">{items.map((item) => row(item, index + 1))}</div>
      </section>;
    })}
  </div>;
}

/**
 * Proposal C: nothing moves under the pointer. The arrow unfolds a folder in
 * place and folds it again; open ancestors stay pinned to the top while the
 * column scrolls, so the way back is always one click away.
 */
export function GpuiAlignmentFileMenuTree({ visible, settings, target, stageSize, keyHandler, onNotice, onDismiss, hintAt }: Props): JSX.Element {
  const [expanded, setExpanded] = useState<string[]>([]);
  const layerRef = useRef<HTMLDivElement>(null);
  const treeRef = useRef<HTMLDivElement>(null);
  const go = useGo(target, onNotice, onDismiss);
  const route = TARGETS[target];
  const clickBrowses = target !== "dialog" && settings.preferInternalBrowser;
  const rootItems = fileMenuRootItems(DEFAULT_CUSTOM, settings.expandOpenedFolder);
  const open = new Set(expanded);
  const rowHeight = rowHeightFor(settings);
  const depth = expanded.reduce((deepest, id) => Math.max(deepest, id.split(">").length), 0);
  const rootLeft = 12;
  const width = Math.min(stageSize.width - 24, rootWidthFor(settings, stageSize.width) + (depth ? 36 + depth * INDENT : 0));
  const columnMax = stageSize.height - TOP - BOTTOM;

  useEffect(() => {
    if (visible) return;
    if (layerRef.current?.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
  }, [visible]);
  useEffect(() => {
    keyHandler.current = (event) => {
      if (!visible || (event.target instanceof Node && layerRef.current?.contains(event.target))) return false;
      if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return false;
      const rows = visibleRows();
      (event.key === "ArrowDown" ? rows[0] : rows[rows.length - 1])?.focus();
      return true;
    };
    return () => { keyHandler.current = null; };
  });

  function visibleRows(): HTMLElement[] { return [...(treeRef.current?.querySelectorAll<HTMLElement>("[data-fmx-id]") ?? [])]; }
  function rowById(id: string): HTMLElement | undefined { return treeRef.current?.querySelector<HTMLElement>(`[data-fmx-id="${CSS.escape(id)}"]`) ?? undefined; }
  function toggle(id: string): void {
    // Folding a folder also folds everything opened inside it.
    const wasOpen = open.has(id);
    setExpanded((old) => wasOpen ? old.filter((other) => other !== id && !other.startsWith(`${id}>`)) : [...old, id]);
    if (!wasOpen) requestAnimationFrame(() => rowById(id)?.parentElement?.querySelector(".fmx-children")?.scrollIntoView({ block: "nearest" }));
  }
  function activate(item: MenuItem, id: string, event: Modifiers): void {
    if (item.disabled) return;
    const notice = actionNotice(item);
    if (notice) { onNotice(notice); return; }
    if (item.group || (item.folder && clickBrowses && !(event.ctrlKey || event.metaKey))) { toggle(id); return; }
    go(item, event);
  }

  function nodes(items: (MenuItem | null)[], level: number, parent?: string): JSX.Element[] {
    return items.map((item, index) => {
      if (!item) return <div key={`sep-${index}`} className="fm-sep" role="separator" />;
      const id = parent ? `${parent}>${item.key}` : item.key;
      const source = sourceOf(item);
      const isOpen = !!source && open.has(id);
      return <div key={id} className="fmx-node" role="none">
        <button type="button" role="treeitem" className={`fm-row fmx-row fmx-tree-row${isOpen ? " is-expanded" : ""}${item.drive ? " is-drive" : ""}`}
          style={{ minHeight: rowHeight, paddingLeft: 8 + level * INDENT, top: isOpen ? level * rowHeight : undefined, zIndex: isOpen ? 20 - level : undefined }}
          disabled={item.disabled} aria-expanded={source ? isOpen : undefined} aria-level={level + 1} title={item.path ?? item.label}
          data-fmx-id={id} data-fmx-parent={parent} data-fmx-label={item.label}
          onMouseDown={(event) => { if (event.button === 1) event.preventDefault(); }}
          onAuxClick={(event) => { if (event.button === 1 && source) toggle(id); }}
          onClick={(event) => { if (event.detail <= 1) activate(item, id, event); }}>
          {rowIcon(item, isOpen)}
          <span className="fm-row-label">{item.label}</span>
          {itemMeta(item)}
          {source && <span role="button" tabIndex={-1} className={`fmx-pin fmx-expand${isOpen ? " is-on" : ""}`} aria-pressed={isOpen}
            title={isOpen ? "收起（再点一次 · ←）" : "原地展开（→ 或 Space）"} aria-label={isOpen ? `收起 ${item.label}` : `展开 ${item.label}`}
            onPointerDown={(event) => event.stopPropagation()} onMouseDown={(event) => event.preventDefault()}
            onClick={(event) => { event.stopPropagation(); toggle(id); }}><NextIcon name="chevron-right" size={11} /></span>}
        </button>
        {isOpen && <div className="fmx-children" role="group" style={{ "--fmx-guide": `${15 + level * INDENT}px` } as CSSProperties}>
          {nodes(cascadeItems(source!), level + 1, id)}
        </div>}
      </div>;
    });
  }

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>): void {
    if (event.defaultPrevented || event.nativeEvent.isComposing || event.key === "Process" || event.keyCode === 229) return;
    const element = (event.target as HTMLElement).closest<HTMLElement>("[data-fmx-id]");
    const handled = element ? treeKeys(event, element) : false;
    if (handled) { event.preventDefault(); event.stopPropagation(); return; }
    if (event.key === "Escape" && !event.shiftKey && !event.ctrlKey && !event.altKey && !event.metaKey) {
      event.preventDefault(); event.stopPropagation(); onDismiss();
    }
  }
  function treeKeys(event: KeyboardEvent<HTMLElement>, element: HTMLElement): boolean {
    const id = element.dataset.fmxId!;
    const parent = element.dataset.fmxParent;
    const expandable = element.hasAttribute("aria-expanded");
    const isOpen = open.has(id);
    const rows = visibleRows();
    const index = rows.indexOf(element);
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      const step = event.key === "ArrowDown" ? 1 : -1;
      for (let offset = 1; offset <= rows.length; offset += 1) {
        const next = rows[(index + step * offset + rows.length * 2) % rows.length] as HTMLButtonElement;
        if (!next.disabled) { next.focus(); break; }
      }
      return true;
    }
    if (event.key === "ArrowRight") {
      if (expandable && !isOpen) toggle(id);
      else if (isOpen) rows.slice(index + 1).find((row) => row.dataset.fmxParent === id && !(row as HTMLButtonElement).disabled)?.focus();
      return true;
    }
    if (event.key === "ArrowLeft") {
      if (isOpen) toggle(id);
      else if (parent) rowById(parent)?.focus();
      return true;
    }
    if (event.key === " ") { if (expandable) toggle(id); return true; }
    if (event.key === "Escape" && !event.shiftKey) {
      // Esc walks back out: fold the folder this row sits in, then the menu.
      if (!parent) return false;
      toggle(parent);
      requestAnimationFrame(() => rowById(parent)?.focus());
      return true;
    }
    if (event.key === "Enter") {
      const item = findItem(id);
      if (item) activate(item, id, event);
      return true;
    }
    if (event.key.length === 1 && !event.ctrlKey && !event.altKey && !event.metaKey) { typeAhead(rows, element, event.key)?.focus(); return true; }
    return false;
  }
  function findItem(id: string): MenuItem | undefined {
    let items = rootItems.filter((item): item is MenuItem => !!item);
    let found: MenuItem | undefined;
    for (const key of id.split(">")) {
      found = items.find((item) => item.key === key);
      const source = found && sourceOf(found);
      items = source ? cascadeItems(source) : [];
    }
    return found;
  }

  const hint = clickBrowses ? <>单击 原地展开，再点收起<i>·</i>Ctrl+单击 {route.verb}<i>·</i>悬停不弹出</>
    : <>单击名称 {route.verb}<i>·</i>点 <Chevron /> 原地展开，再点收起<i>·</i>悬停不弹出</>;
  return <div className="fm-layer fmx-layer" ref={layerRef} hidden={!visible} aria-hidden={!visible} onKeyDown={onKeyDown}
    style={{ "--fm-font": `${settings.menuFontSize}px` } as CSSProperties}>
    {hintAt && <div className="fm-hint" style={hintAt}>
      <TargetChip target={target} />{hint}
      {expanded.length > 0 && <button type="button" className="fmx-fold-all" onClick={() => { setExpanded([]); requestAnimationFrame(() => visibleRows()[0]?.focus({ preventScroll: true })); }}>全部收起</button>}
    </div>}
    <div className="fm-root fmx-tree" role="tree" aria-label="文件菜单" ref={treeRef}
      style={{ left: rootLeft, top: TOP, width, maxHeight: columnMax, "--fmx-row": `${rowHeight}px` } as CSSProperties}>
      {nodes(rootItems, 0)}
    </div>
  </div>;
}

function Chevron(): JSX.Element { return <span className="fmx-hint-chevron"><NextIcon name="chevron-right" size={10} /></span>; }
