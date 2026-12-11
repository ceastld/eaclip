import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import { NextIcon, NextTitlebar } from "./GpuiAlignmentNextStage";
import { GpuiHistoryContextMenuPreview, type HistoryMenuActionKey, type HistoryMenuPreviewItem, type HistoryMenuPeer } from "./GpuiHistoryContextMenuPreview";
import "./GpuiAlignmentFavoriteSaveStage.css";

type Folder = { id: string; name: string; parent?: string };
type Column = { parent?: string; top: number };
type Placement = { left: number; top: number; height: number; width: number; direction: number; columns: number };
type NoticeClock = { generation: number; remaining: number; started: number; paused: boolean; timer?: number };
type ContextSession = { generation: number; ids: string[]; point: { x: number; y: number } };
const FOLDERS: Folder[] = [
  { id: "work", name: "工作" }, { id: "personal", name: "个人" },
  { id: "reference", name: "参考资料" }, { id: "inbox", name: "稍后整理" },
  { id: "projects", name: "项目", parent: "work" }, { id: "work-copy", name: "常用文本", parent: "work" },
  { id: "work-links", name: "网址", parent: "work" },
  { id: "clip", name: "剪贴板", parent: "projects" }, { id: "site", name: "产品网站", parent: "projects" },
  { id: "design", name: "界面设计", parent: "clip" }, { id: "research", name: "调研记录", parent: "clip" },
  { id: "personal-copy", name: "常用文本", parent: "personal" },
  { id: "travel", name: "旅行", parent: "personal" }, { id: "personal-links", name: "网址", parent: "personal" },
  { id: "typography", name: "字体与排版", parent: "reference" },
  { id: "reference-design", name: "界面设计", parent: "reference" },
  { id: "components", name: "组件参考", parent: "reference-design" },
  { id: "motion", name: "动效参考", parent: "reference-design" }
];
const HISTORY = [
  { id: "note", title: "让常用内容更容易找到，也更容易放回原处。", kind: "文本", icon: "text" },
  { id: "link", title: "产品设计参考 · example.com/design", kind: "网址", icon: "link" },
  { id: "files", title: "交互说明.md · 界面草图.png", kind: "文件", icon: "file" }
] as const;
const BY_ID = new Map(FOLDERS.map((folder) => [folder.id, folder]));
const children = (id?: string): Folder[] => FOLDERS.filter((folder) => folder.parent === id);
function path(id?: string): string {
  const folder = id ? BY_ID.get(id) : undefined;
  return folder ? [folder.parent ? path(folder.parent) : "", folder.name].filter(Boolean).join(" / ") : "全部收藏夹";
}

export { FOLDERS as FAVORITE_SAVE_FOLDERS, HISTORY as FAVORITE_SAVE_HISTORY, path as favoriteSaveFolderPath };

/** Fixed folders and history only; saving and undo never leave this component. */
export function GpuiAlignmentFavoriteSaveStage(): JSX.Element {
  const [selected, setSelected] = useState<string[]>(["note"]);
  const [multiSelect, setMultiSelect] = useState(false);
  const [previewAction, setPreviewAction] = useState("");
  const [contextMenu, setContextMenu] = useState<ContextSession>();
  const [pinnedIds, setPinnedIds] = useState<string[]>([]);
  const contextGeneration = useRef(0);
  const contextReturnFocus = useRef<HTMLElement>();
  const selectionAnchor = useRef(0);
  const activeItem = useRef<string>("note");
  const selectAllRef = useRef<HTMLInputElement>(null);
  const selectionModeRef = useRef<HTMLButtonElement>(null);
  const [session, setSession] = useState<string[]>([]);
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [columns, setColumns] = useState<Column[]>([{ top: 0 }]);
  const [placement, setPlacement] = useState<Placement>({ left: 0, top: 0, height: 380, width: 260, direction: -1, columns: 1 });
  const [target, setTarget] = useState<string>();
  const [recent, setRecent] = useState(["design", "work-copy", "personal-copy"]);
  const [saved, setSaved] = useState<{ folder?: string; count: number; previous: string[] }>();
  const [undoNotice, setUndoNotice] = useState(false);
  const rootRef = useRef<HTMLElement>(null);
  const popupRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const noticeRef = useRef<HTMLDivElement>(null);
  const noticeClock = useRef<NoticeClock>();
  const noticeGeneration = useRef(0);
  const noticePointer = useRef(false);
  const noticeFocused = useRef(false);
  const openTimer = useRef<number>();
  const branchTimer = useRef<number>();
  const closeTimer = useRef<number>();
  const composing = useRef(false);
  const pointerWithin = useRef(false);

  const clearNoticeClock = () => {
    window.clearTimeout(noticeClock.current?.timer);
    noticeClock.current = undefined;
    noticeGeneration.current += 1;
  };
  const closeNotice = () => {
    clearNoticeClock(); setSaved(undefined); setUndoNotice(false);
  };
  const startNoticeClock = (clock: NoticeClock) => {
    if (noticeClock.current !== clock || clock.paused) return;
    clock.started = performance.now();
    clock.timer = window.setTimeout(() => {
      if (noticeClock.current === clock && noticeGeneration.current === clock.generation && !clock.paused) closeNotice();
    }, clock.remaining);
  };
  const pauseNotice = () => {
    const clock = noticeClock.current;
    if (!clock || clock.paused) return;
    window.clearTimeout(clock.timer);
    clock.remaining = Math.max(0, clock.remaining - (performance.now() - clock.started));
    clock.paused = true;
  };
  const resumeNotice = () => {
    const clock = noticeClock.current;
    if (!clock?.paused || noticePointer.current || noticeFocused.current) return;
    clock.paused = false;
    clock.remaining = Math.max(1000, clock.remaining);
    startNoticeClock(clock);
  };
  const clearTimers = () => {
    window.clearTimeout(openTimer.current);
    window.clearTimeout(branchTimer.current);
    window.clearTimeout(closeTimer.current);
  };
  const dismiss = (restoreFocus = false) => {
    clearTimers(); pointerWithin.current = false; setOpen(false); setTarget(undefined);
    if (restoreFocus) triggerRef.current?.focus();
  };
  const showForSelection = (ids: string[]) => {
    clearTimers();
    if (open || ids.length === 0) return;
    setSession([...ids]); setColumns([{ top: 0 }]); setQuery(""); setTarget(undefined); setOpen(true);
  };
  const show = () => { if (!contextMenu) showForSelection(selected); };
  const inMenu = (node: EventTarget | null) => node instanceof Node
    && (popupRef.current?.contains(node) || triggerRef.current?.contains(node));
  const keepOpen = () => { pointerWithin.current = true; window.clearTimeout(closeTimer.current); };
  const scheduleClose = () => {
    window.clearTimeout(closeTimer.current);
    closeTimer.current = window.setTimeout(() => {
      if (!pointerWithin.current && document.activeElement !== inputRef.current && !composing.current) dismiss();
    }, 360);
  };
  const leaveMenu = (next: EventTarget | null) => {
    if (inMenu(next)) return;
    pointerWithin.current = false;
    window.clearTimeout(branchTimer.current);
    scheduleClose();
  };

  useEffect(() => () => clearTimers(), []);
  useEffect(() => {
    clearNoticeClock();
    if (!saved && !undoNotice) return;
    noticePointer.current = noticeRef.current?.matches(":hover") ?? false;
    noticeFocused.current = noticeRef.current?.contains(document.activeElement) ?? false;
    const clock: NoticeClock = { generation: noticeGeneration.current, remaining: saved ? 2500 : 1500,
      started: performance.now(), paused: noticePointer.current || noticeFocused.current };
    noticeClock.current = clock;
    startNoticeClock(clock);
    return () => {
      if (noticeClock.current === clock) clearNoticeClock();
    };
  }, [saved, undoNotice]);
  useLayoutEffect(() => {
    if (!open) return;
    const root = rootRef.current;
    const trigger = triggerRef.current;
    if (!root || !trigger) return;
    const measure = () => {
      const bounds = root.getBoundingClientRect();
      const button = trigger.getBoundingClientRect();
      const width = Math.min(260, Math.max(180, bounds.width - 16));
      const below = bounds.bottom - button.bottom - 14;
      const above = button.top - bounds.top - 14;
      const openBelow = below >= 240 || below >= above;
      const height = Math.min(420, Math.max(0, openBelow ? below : above));
      const left = Math.max(8, Math.min(button.right - bounds.left - width, bounds.width - width - 8));
      const leftRoom = left - 8;
      const rightRoom = bounds.width - left - width - 8;
      const direction = rightRoom > leftRoom ? 1 : -1;
      const capacity = Math.min(3, 1 + Math.floor(Math.max(leftRoom, rightRoom) / 210));
      setPlacement({ left, top: openBelow ? button.bottom - bounds.top + 6 : button.top - bounds.top - height - 6,
        width, height, direction, columns: capacity });
      setColumns((current) => current.slice(0, capacity));
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(root);
    return () => observer.disconnect();
  }, [open]);
  useEffect(() => {
    if (!open) return;
    const outside = (event: PointerEvent) => {
      if (event.target instanceof Node && !popupRef.current?.contains(event.target) && !triggerRef.current?.contains(event.target)) dismiss();
    };
    const escape = (event: globalThis.KeyboardEvent) => {
      if (event.key === "Escape" && !event.isComposing && !composing.current) {
        event.preventDefault(); event.stopPropagation(); dismiss(true);
      }
    };
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("keydown", escape, true);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("keydown", escape, true);
    };
  }, [open]);

  const save = (folder?: Folder, ids = session) => {
    if (!ids.length) return;
    clearNoticeClock();
    setSaved({ folder: folder?.id, count: ids.length, previous: recent });
    if (folder) setRecent([folder.id, ...recent.filter((id) => id !== folder.id)].slice(0, 3));
    setUndoNotice(false); dismiss(true);
  };
  const changeSelection = (ids: string[]) => {
    dismiss(); setContextMenu(undefined); setPreviewAction(""); setSelected(ids);
  };
  const enterSelection = () => {
    dismiss(); setContextMenu(undefined); setPreviewAction(""); setMultiSelect(true);
    requestAnimationFrame(() => rootRef.current?.querySelector<HTMLButtonElement>(`[data-fs-history-id="${activeItem.current}"]`)?.focus());
  };
  const finishSelection = () => {
    dismiss(); setContextMenu(undefined); setMultiSelect(false); setPreviewAction("");
    const id = selected.includes(activeItem.current) ? activeItem.current : selected[selected.length - 1] ?? activeItem.current;
    activeItem.current = id;
    selectionAnchor.current = HISTORY.findIndex((item) => item.id === id);
    setSelected([id]);
    requestAnimationFrame(() => selectionModeRef.current?.focus());
  };
  const chooseRow = (index: number, modifiers: Pick<MouseEvent, "ctrlKey" | "metaKey" | "shiftKey">) => {
    const item = HISTORY[index];
    activeItem.current = item.id;
    if (modifiers.shiftKey) {
      const from = Math.min(selectionAnchor.current, index), to = Math.max(selectionAnchor.current, index);
      const ids = HISTORY.slice(from, to + 1).map((row) => row.id);
      changeSelection(ids);
      if (ids.length > 1) setMultiSelect(true);
    } else if (multiSelect || modifiers.ctrlKey || modifiers.metaKey) {
      selectionAnchor.current = index;
      const ids = selected.includes(item.id) ? selected.filter((id) => id !== item.id) : [...selected, item.id];
      // In normal mode, modifier selection keeps the existing single-item floor.
      // Once entered, checkbox mode stays active even with zero checked items.
      changeSelection(!multiSelect && !ids.length ? [item.id] : ids);
      if (ids.length > 1) setMultiSelect(true);
    } else {
      selectionAnchor.current = index;
      changeSelection([item.id]); closeNotice(); setPreviewAction("已模拟粘贴 1 项");
    }
  };
  const openRowMenu = (index: number, point: { x: number; y: number }) => {
    const item = HISTORY[index];
    const ids = selected.includes(item.id) ? [...selected] : [item.id];
    if (!selected.includes(item.id)) {
      setSelected(ids); activeItem.current = item.id; selectionAnchor.current = index;
    }
    dismiss(); setPreviewAction("");
    contextReturnFocus.current = rootRef.current?.querySelector<HTMLButtonElement>(`[data-fs-history-id="${item.id}"]`) ?? undefined;
    setContextMenu({ generation: ++contextGeneration.current, ids, point });
  };
  const dismissContext = (restoreFocus: boolean) => {
    setContextMenu(undefined);
    if (restoreFocus) contextReturnFocus.current?.focus({ preventScroll: true });
  };
  const contextAction = (key: HistoryMenuActionKey, peer?: HistoryMenuPeer) => {
    if (!contextMenu) return;
    const ids = [...contextMenu.ids], count = ids.length;
    dismissContext(key !== "favorite");
    if (key === "favorite") {
      showForSelection(ids);
      // This is an explicit menu choice, unlike a hover. Enter the existing
      // keyboard picker path so Enter cannot accidentally activate the star.
      requestAnimationFrame(() => inputRef.current?.focus({ preventScroll: true })); return;
    }
    if (key === "lan-share" && peer) {
      closeNotice();
      setPreviewAction(peer.online ? `已模拟发送 ${count} 项到「${peer.name}」` : `已模拟将 ${count} 项排队发送到「${peer.name}」`);
      return;
    }
    if (key === "pin-toggle") {
      setPinnedIds((current) => ids.reduce((next, id) => next.includes(id) ? next.filter((value) => value !== id) : [...next, id], current));
    }
    const label: Record<HistoryMenuActionKey, string> = {
      "paste": `粘贴 ${count} 项`, "copy-only": `复制 ${count} 项`, "favorite": "收藏",
      "pin-toggle": `切换 ${count} 项的置顶状态`, "delete": `删除 ${count} 项`,
      "paste-plain-text": "粘贴所选项中的纯文本", "reverse-paste": `逆序粘贴 ${count} 项`, "fifo-paste": "打开连续粘贴",
      "reveal-file": "定位首项文件", "reveal-folder": "定位首项文件夹", "edit": "打开内容编辑",
      "lan-share": `发送 ${count} 项到所有设备`, "split-lines": "按行拆分", "split-files": "按文件拆分",
      "copy-as-gif": "复制为 GIF", "distinct": "整理全部历史中的重复记录"
    };
    closeNotice(); setPreviewAction(`已模拟${label[key]}`);
  };
  const rowKeys = (event: KeyboardEvent<HTMLButtonElement>, index: number) => {
    if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
      event.preventDefault(); event.stopPropagation();
      const rect = event.currentTarget.getBoundingClientRect();
      openRowMenu(index, { x: rect.left + Math.min(100, rect.width / 2), y: rect.top + rect.height / 2 }); return;
    }
    if (!["ArrowUp", "ArrowDown", "Home", "End"].includes(event.key)) return;
    event.preventDefault();
    const next = event.key === "Home" ? 0 : event.key === "End" ? HISTORY.length - 1
      : Math.max(0, Math.min(HISTORY.length - 1, index + (event.key === "ArrowDown" ? 1 : -1)));
    if (event.shiftKey) chooseRow(next, { shiftKey: true, ctrlKey: false, metaKey: false });
    else if (!multiSelect) {
      activeItem.current = HISTORY[next].id; selectionAnchor.current = next; changeSelection([HISTORY[next].id]);
    }
    rootRef.current?.querySelector<HTMLButtonElement>(`[data-fs-history-id="${HISTORY[next].id}"]`)?.focus();
  };
  useLayoutEffect(() => {
    if (selectAllRef.current) selectAllRef.current.indeterminate = selected.length > 0 && selected.length < HISTORY.length;
  }, [selected, multiSelect]);
  const favoriteButton = () => <button key="favorite-save" ref={triggerRef} type="button" className={`fs-trigger${open ? " is-open" : ""}`} disabled={!selected.length}
    aria-label="单击收藏到总目录，悬停选择文件夹" aria-haspopup="dialog" aria-expanded={open} title="单击收藏到总目录；悬停选择文件夹" onClick={() => save(undefined, [...selected])}
    onPointerEnter={() => { if (contextMenu) return; keepOpen(); window.clearTimeout(openTimer.current); openTimer.current = window.setTimeout(show, 200); }}
    onPointerLeave={(event) => { window.clearTimeout(openTimer.current); leaveMenu(event.relatedTarget); }}
    onKeyDown={(event) => { if (event.key === "ArrowDown") { event.preventDefault(); show(); requestAnimationFrame(() => inputRef.current?.focus()); } }}>
    <NextIcon name="star" /></button>;
  const focusColumn = (index: number) => requestAnimationFrame(() => {
    popupRef.current?.querySelector<HTMLButtonElement>(`[data-fs-column="${index}"] [data-fs-choice]`)?.focus();
  });
  const enter = (folder: Folder, index: number, row: HTMLElement, keyboard = false) => {
    window.clearTimeout(branchTimer.current);
    if (!children(folder.id).length) {
      setColumns((current) => current.slice(0, index + 1)); return;
    }
    // At the screen edge, only the explicit arrow drills in place. Merely
    // hovering must leave the parent row available to click and save into.
    if (index + 1 >= placement.columns && !keyboard) return;
    const bounds = rootRef.current?.getBoundingClientRect();
    const top = bounds ? Math.max(8, Math.min(row.getBoundingClientRect().top - bounds.top,
      bounds.height - Math.min(260, 70 + children(folder.id).length * 32) - 8)) : placement.top;
    const nextIndex = Math.min(index + 1, placement.columns - 1);
    setColumns((current) => [...current.slice(0, nextIndex), { parent: folder.id, top }]);
    if (keyboard) focusColumn(nextIndex);
  };
  const hover = (folder: Folder, index: number, row: HTMLElement) => {
    window.clearTimeout(branchTimer.current); window.clearTimeout(closeTimer.current);
    setTarget(folder.id);
    // Switching the parent waits longer while a child column is open, so a
    // diagonal move can reach it and cancel this pending switch.
    branchTimer.current = window.setTimeout(() => enter(folder, index, row), columns.length > index + 1 ? 360 : 180);
  };
  const back = (index: number) => {
    window.clearTimeout(branchTimer.current);
    const current = columns[index];
    setColumns((all) => [...all.slice(0, index), { parent: current.parent ? BY_ID.get(current.parent)?.parent : undefined, top: current.top }]);
    focusColumn(index);
  };
  const menuKeys = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.nativeEvent.isComposing || composing.current) return;
    const element = event.target as HTMLElement;
    const container = element.closest<HTMLElement>("[data-fs-column]");
    if (element === inputRef.current) {
      if (event.key === "ArrowDown") {
        event.preventDefault();
        popupRef.current?.querySelector<HTMLButtonElement>("[data-fs-results] [data-fs-choice], [data-fs-column='0'] [data-fs-choice]")?.focus();
      }
      if (event.key === "Enter") event.preventDefault();
      return;
    }
    const buttons = Array.from((container ?? popupRef.current)?.querySelectorAll<HTMLButtonElement>("[data-fs-choice]") ?? []);
    const position = buttons.indexOf(element as HTMLButtonElement);
    if (["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) {
      event.preventDefault();
      const next = event.key === "Home" ? 0 : event.key === "End" ? buttons.length - 1
        : (position + (event.key === "ArrowDown" ? 1 : -1) + buttons.length) % buttons.length;
      buttons[next]?.focus();
    } else if (event.key === "ArrowRight" && element.dataset.folder && container) {
      event.preventDefault(); enter(BY_ID.get(element.dataset.folder)!, Number(container.dataset.fsColumn), element.parentElement!, true);
    } else if (event.key === "ArrowLeft" && container) {
      event.preventDefault();
      const index = Number(container.dataset.fsColumn);
      const currentParent = columns[index].parent;
      const drilled = currentParent && BY_ID.get(currentParent)?.parent !== columns[index - 1]?.parent;
      if ((index === 0 && currentParent) || drilled) back(index);
      else if (index > 0) {
        setColumns((all) => all.slice(0, index));
        requestAnimationFrame(() => popupRef.current?.querySelector<HTMLButtonElement>(
          `[data-fs-column="${index - 1}"] [data-folder="${currentParent}"]`)?.focus());
      }
    }
  };
  const needle = query.trim().toLocaleLowerCase();
  const matches = needle ? FOLDERS.filter((folder) => path(folder.id).toLocaleLowerCase().includes(needle)) : [];
  const folderRow = (folder: Folder, index: number, detailed = false) => {
    const hasChildren = children(folder.id).length > 0;
    const expanded = columns[index + 1]?.parent === folder.id;
    return <div key={folder.id} className={`fs-folder${expanded ? " is-expanded" : ""}`}
      onPointerEnter={(event) => {
        if (detailed) { window.clearTimeout(branchTimer.current); setTarget(folder.id); }
        else hover(folder, index, event.currentTarget);
      }}>
      <button type="button" className="fs-folder-save" data-fs-choice data-folder={folder.id}
        aria-label={`收藏到「${path(folder.id)}」`} title={`收藏到「${path(folder.id)}」`} onFocus={() => setTarget(folder.id)} onClick={() => save(folder)}>
        <NextIcon name={expanded ? "folder-open" : "folder-closed"} />
        <span className="fs-folder-label"><strong>{folder.name}</strong>{detailed && <small>{path(folder.id)}</small>}</span>
      </button>
      {hasChildren && !detailed && <button type="button" className="fs-enter" aria-label={`展开「${path(folder.id)}」`}
        title="进入下级文件夹" aria-expanded={expanded}
        onClick={(event) => enter(folder, index, event.currentTarget.parentElement!, true)}><NextIcon name="chevron-right" size={14} /></button>}
    </div>;
  };

  return <section ref={rootRef} className="gpui-align-stage next-stage fs-stage" aria-label="收藏到文件夹设计预览" data-selection-mode={multiSelect ? "multiple" : "normal"}
    onKeyDown={(event) => {
      if (event.key === "Escape" && multiSelect && !open && !contextMenu && !event.nativeEvent.isComposing) {
        event.preventDefault(); event.stopPropagation(); finishSelection();
      }
    }}>
    <NextTitlebar view="clipboard" onView={() => {}} paused={false} onPausedChange={() => {}}
      search={{ view: "clipboard", query: "", onQuery: () => {} }} />
    <div className={`fs-toolbar${multiSelect ? " is-selecting" : ""}`}>
      {multiSelect ? <><label className="fs-select-all" title="全选／取消全选"><input ref={selectAllRef} type="checkbox" aria-label="全选条目"
        checked={selected.length === HISTORY.length} onChange={(event) => changeSelection(event.target.checked ? HISTORY.map((item) => item.id) : [])} /></label>
        <span className="fs-selection-count" aria-live="polite">已选 {selected.length} 项</span><span className="fs-toolbar-space" />
        {favoriteButton()}
        <button type="button" className="fs-selection-paste" disabled={!selected.length} title="预览粘贴选中的条目"
          onClick={() => { dismiss(); closeNotice(); setPreviewAction(`已模拟粘贴 ${selected.length} 项`); }}>粘贴</button>
        <button key="selection-mode" ref={selectionModeRef} type="button" className="fs-mode-button" onClick={finishSelection}>完成</button>
      </> : <><NextIcon name="clipboard" /><span>剪贴板</span><span className="fs-toolbar-space" />
        <button key="selection-mode" ref={selectionModeRef} type="button" className="fs-mode-button fs-mode-icon" aria-label="选择条目" title="选择条目（Ctrl／Shift）"
          onClick={enterSelection}><span className="fs-selection fs-selection-entry is-checked" aria-hidden="true" /></button></>}
    </div>
    <div className="fs-history">
      {HISTORY.map((item, index) => <article key={item.id} className={`fs-history-row${selected.includes(item.id) ? " is-selected" : ""}${!multiSelect && selected.includes(item.id) ? " has-actions" : ""}`}
        onContextMenu={(event) => { event.preventDefault(); event.stopPropagation(); openRowMenu(index, { x: event.clientX, y: event.clientY }); }}>
        <button type="button" className="fs-history-choice" data-fs-history-id={item.id} role={multiSelect ? "checkbox" : undefined}
          aria-checked={multiSelect ? selected.includes(item.id) : undefined} aria-label={`${multiSelect ? "选择" : "粘贴"}${item.kind}条目：${item.title}`}
          onClick={(event) => chooseRow(index, event)} onKeyDown={(event) => rowKeys(event, index)}>
          {multiSelect && <span className={`fs-selection${selected.includes(item.id) ? " is-checked" : ""}`} aria-hidden="true" />}
          <span className="fs-history-body"><span className="fs-kind"><NextIcon name={item.icon} size={13} />{item.kind}{pinnedIds.includes(item.id) && <NextIcon name="pin-top" size={11} />}</span><span className="fs-history-title">{item.title}</span></span>
        </button>
        {!multiSelect && !contextMenu && selected.includes(item.id) && <div className="fs-item-actions"><button type="button" title="复制"><NextIcon name="copy" /></button>
          <button type="button" title="置顶"><NextIcon name="pin-top" /></button>
          {favoriteButton()}</div>}
      </article>)}
    </div>
    <footer className="fs-footer"><span>{HISTORY.length} 条</span><span className="fs-preview-action" title={previewAction} aria-live="polite">{previewAction}</span><button type="button" title="添加"><NextIcon name="plus" /></button><button type="button" title="列表设置"><NextIcon name="sliders" /></button></footer>

    {contextMenu && rootRef.current && <GpuiHistoryContextMenuPreview key={contextMenu.generation}
      point={contextMenu.point} container={rootRef.current.closest<HTMLElement>(".gpui-align-page")!}
      items={contextMenu.ids.map((id): HistoryMenuPreviewItem => {
        const item = HISTORY.find((row) => row.id === id)!;
        return { id, title: item.title, kind: id === "files" ? "file" : "text", kindLabel: item.kind,
          icon: item.icon, pinned: pinnedIds.includes(id), fileCount: id === "files" ? 2 : undefined };
      })} onDismiss={dismissContext} onAction={contextAction} />}

    {(saved || undoNotice) && <div ref={noticeRef} className="fs-notice" role="status" aria-live="polite" aria-atomic="true"
      onPointerEnter={() => { noticePointer.current = true; pauseNotice(); }}
      onPointerLeave={() => { noticePointer.current = false; resumeNotice(); }}
      onFocusCapture={() => { noticeFocused.current = true; pauseNotice(); }}
      onBlurCapture={(event) => {
        if (event.relatedTarget instanceof Node && event.currentTarget.contains(event.relatedTarget)) return;
        noticeFocused.current = false; resumeNotice();
      }}>
      <span className="fs-notice-icon"><NextIcon name="star" size={14} /></span>
      <strong className="fs-notice-title">{saved ? `已收藏 ${saved.count} 项` : "已撤销收藏"}</strong>
      {saved && <button type="button" className="fs-notice-undo"
        onClick={() => { clearNoticeClock(); setRecent(saved.previous); setSaved(undefined); setUndoNotice(true); }}>撤销</button>}
      <button type="button" className="fs-notice-close" aria-label="关闭收藏提示" title="关闭提示"
        onClick={closeNotice}><NextIcon name="close" size={12} /></button>
      {saved && <span className="fs-notice-path" title={saved.folder ? path(saved.folder) : "总目录"}>{saved.folder ? path(saved.folder) : "总目录"}</span>}
    </div>}

    {open && <div ref={popupRef} className="fs-popup" role="dialog" aria-label={`收藏 ${session.length} 项到文件夹`}
      style={{ left: placement.left, top: placement.top, width: placement.width, maxHeight: placement.height }} onKeyDown={menuKeys}
      onPointerEnter={keepOpen}
      onPointerLeave={(event) => leaveMenu(event.relatedTarget)}>
      <div className="fs-popup-heading"><NextIcon name="star" /><strong>收藏到</strong><span>{session.length} 项</span><button type="button" aria-label="关闭收藏菜单" onClick={() => dismiss(true)}><NextIcon name="close" size={14} /></button></div>
      <label className="fs-search"><NextIcon name="search" size={14} /><input ref={inputRef} value={query} placeholder="搜索文件夹或路径" aria-label="搜索收藏文件夹"
        onChange={(event) => { window.clearTimeout(branchTimer.current); setQuery(event.target.value); setColumns([{ top: 0 }]); setTarget(undefined); }}
        onFocus={() => window.clearTimeout(closeTimer.current)} onBlur={() => { if (!pointerWithin.current) scheduleClose(); }}
        onCompositionStart={() => { composing.current = true; window.clearTimeout(closeTimer.current); }} onCompositionEnd={() => { composing.current = false; if (!pointerWithin.current) scheduleClose(); }} />
        {query && <button type="button" aria-label="清空目录搜索" onClick={() => { setQuery(""); inputRef.current?.focus(); }}><NextIcon name="close" size={12} /></button>}</label>
      {needle ? <div className="fs-search-results fs-scroll" data-fs-results>
        <div className="fs-section-label">{matches.length ? `${matches.length} 个文件夹` : "未找到文件夹"}</div>
        {matches.map((folder) => folderRow(folder, 0, true))}
      </div> : <>
        <div className="fs-body fs-scroll">
        <div className="fs-recents"><div className="fs-section-label">最近收藏到</div>{recent.map((id) => folderRow(BY_ID.get(id)!, 0, true))}</div>
        <div className="fs-root-folders" data-fs-column="0">
          <div className="fs-column-title">{columns[0].parent && <button type="button" aria-label="返回上一级收藏夹" onClick={() => back(0)}><NextIcon name="chevron-left" size={14} /></button>}
            <span>{columns[0].parent ? path(columns[0].parent) : "全部收藏夹"}</span></div>
          <div>{children(columns[0].parent).map((folder) => folderRow(folder, 0))}</div>
        </div>
        </div>
        {columns.slice(1).map((column, offset) => {
          const index = offset + 1;
          return <div key={index} className="fs-child-popup" data-fs-column={index}
            style={{ left: placement.direction === 1 ? placement.width + (index - 1) * 210 : -index * 210,
              top: column.top - placement.top, maxHeight: Math.max(110, (rootRef.current?.clientHeight ?? 520) - column.top - 8) }}
            onPointerEnter={() => window.clearTimeout(branchTimer.current)}>
            <div className="fs-column-title"><button type="button" aria-label="返回上一级收藏夹" onClick={() => back(index)}><NextIcon name="chevron-left" size={14} /></button><span>{path(column.parent)}</span></div>
            <div className="fs-scroll">{children(column.parent).map((folder) => folderRow(folder, index))}</div>
          </div>;
        })}
      </>}
      <div className="fs-target"><span>{target ? "收藏到" : "点击文件夹即可收藏"}</span>{target && <strong>{path(target)}</strong>}</div>
    </div>}
  </section>;
}
