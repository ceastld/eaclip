import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { NextIcon, NextTitlebar } from "./GpuiAlignmentNextStage";
import { FAVORITE_SAVE_FOLDERS as FOLDERS, FAVORITE_SAVE_HISTORY as HISTORY, favoriteSaveFolderPath as path } from "./GpuiAlignmentFavoriteSaveStage";
import "./GpuiAlignmentFavoritePickerStage.css";

type Folder = (typeof FOLDERS)[number];
type Placement = { left: number; top: number; width: number; height: number; side: "above" | "below" };
const BY_ID = new Map(FOLDERS.map((folder) => [folder.id, folder]));
const children = (parent?: string) => FOLDERS.filter((folder) => folder.parent === parent);
function ancestors(id?: string): Folder[] {
  const result: Folder[] = [];
  for (let folder = id ? BY_ID.get(id) : undefined; folder; folder = folder.parent ? BY_ID.get(folder.parent) : undefined) result.unshift(folder);
  return result;
}

/** Click-only proposal. All collection and undo state is local to this fixture. */
export function GpuiAlignmentFavoritePickerStage(): JSX.Element {
  const [selected, setSelected] = useState<string[]>(["note"]);
  const [source, setSource] = useState<string[]>([]);
  const [open, setOpen] = useState(false);
  const [folderId, setFolderId] = useState<string>();
  const [query, setQuery] = useState("");
  const [recent, setRecent] = useState(["design", "work-copy", "personal-copy"]);
  const [saved, setSaved] = useState<{ id: string; count: number; previous: string[] }>();
  const [undone, setUndone] = useState(false);
  const [placement, setPlacement] = useState<Placement>({ left: 8, top: 120, width: 300, height: 340, side: "below" });
  const stageRef = useRef<HTMLElement>(null);
  const popupRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);
  const submitRef = useRef<HTMLButtonElement>(null);
  const composing = useRef(false);
  const focusSearchOnOpen = useRef(false);
  const focusFrame = useRef<number>();

  const close = (restoreFocus = false) => {
    window.cancelAnimationFrame(focusFrame.current ?? 0);
    setOpen(false); composing.current = false;
    if (restoreFocus) triggerRef.current?.focus();
  };
  const show = (focusSearch = false) => {
    if (!selected.length) return;
    if (open) { if (focusSearch) inputRef.current?.focus(); return; }
    focusSearchOnOpen.current = focusSearch;
    setSource([...selected]); setFolderId(undefined); setQuery(""); setOpen(true);
  };
  const navigate = (id?: string, focusId?: string) => {
    setFolderId(id); setQuery("");
    if (bodyRef.current) bodyRef.current.scrollTop = 0;
    window.cancelAnimationFrame(focusFrame.current ?? 0);
    focusFrame.current = window.requestAnimationFrame(() => {
      const choices = Array.from(popupRef.current?.querySelectorAll<HTMLButtonElement>("[data-fp-choice]") ?? []);
      (choices.find((button) => button.dataset.fpMode === "browse" && button.dataset.folder === focusId)
        ?? choices.find((button) => button.dataset.fpMode === "browse") ?? submitRef.current)?.focus();
    });
  };
  const save = (id: string) => {
    setSaved({ id, count: source.length, previous: recent });
    setRecent([id, ...recent.filter((other) => other !== id)].slice(0, 3));
    setUndone(false); close(true);
  };
  useEffect(() => () => window.cancelAnimationFrame(focusFrame.current ?? 0), []);

  useLayoutEffect(() => {
    if (!open) return;
    const stage = stageRef.current;
    const trigger = triggerRef.current;
    if (!stage || !trigger) return;
    const measure = () => {
      const bounds = stage.getBoundingClientRect();
      const button = trigger.getBoundingClientRect();
      const below = bounds.bottom - button.bottom - 14;
      const above = button.top - bounds.top - 14;
      const side = below >= 240 || below >= above ? "below" : "above";
      const width = Math.min(300, bounds.width - 16);
      const height = Math.min(440, Math.max(0, side === "below" ? below : above));
      setPlacement({ width, height, side,
        left: Math.max(8, Math.min(button.right - bounds.left - width, bounds.width - width - 8)),
        top: side === "below" ? button.bottom - bounds.top + 6 : button.top - bounds.top - height - 6 });
    };
    measure();
    if (focusSearchOnOpen.current) { focusSearchOnOpen.current = false; inputRef.current?.focus(); }
    const observer = new ResizeObserver(measure); observer.observe(stage);
    window.addEventListener("resize", measure);
    return () => { observer.disconnect(); window.removeEventListener("resize", measure); };
  }, [open]);
  useEffect(() => {
    if (!open) return;
    const outside = (event: PointerEvent) => {
      if (event.target instanceof Node && !popupRef.current?.contains(event.target) && !triggerRef.current?.contains(event.target)) close();
    };
    const escape = (event: globalThis.KeyboardEvent) => {
      if (event.key === "Escape" && !event.isComposing && !composing.current && event.keyCode !== 229) {
        event.preventDefault(); event.stopPropagation(); close(true);
      }
    };
    const blur = () => close();
    const focusOutside = (event: FocusEvent) => {
      if (event.target instanceof Node && !popupRef.current?.contains(event.target) && !triggerRef.current?.contains(event.target)) close();
    };
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("keydown", escape, true);
    document.addEventListener("focusin", focusOutside, true);
    window.addEventListener("blur", blur);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("keydown", escape, true);
      document.removeEventListener("focusin", focusOutside, true);
      window.removeEventListener("blur", blur);
    };
  }, [open]);

  const menuKeys = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.nativeEvent.isComposing || composing.current || event.keyCode === 229) return;
    if (event.key === "Tab") {
      // Let native Tab leave the panel. It never wraps or traps focus here.
      focusFrame.current = window.requestAnimationFrame(() => {
        if (!popupRef.current?.contains(document.activeElement)) close();
      });
      return;
    }
    if (event.key === "Enter" && event.repeat) { event.preventDefault(); return; }
    const element = event.target as HTMLElement;
    if (element === inputRef.current && event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    const choices = Array.from(popupRef.current?.querySelectorAll<HTMLButtonElement>("[data-fp-choice]") ?? []);
    const index = choices.indexOf(element as HTMLButtonElement);
    if (["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key) && choices.length) {
      event.preventDefault();
      const next = event.key === "Home" ? 0 : event.key === "End" ? choices.length - 1
        : index < 0 ? event.key === "ArrowUp" ? choices.length - 1 : 0
          : (index + (event.key === "ArrowUp" ? -1 : 1) + choices.length) % choices.length;
      choices[next]?.focus(); choices[next]?.scrollIntoView({ block: "nearest" });
    } else if (event.key === "ArrowLeft" && folderId) {
      event.preventDefault(); navigate(BY_ID.get(folderId)?.parent, folderId);
    }
  };
  const needle = query.trim().toLocaleLowerCase();
  const results = needle ? FOLDERS.filter((folder) => path(folder.id).toLocaleLowerCase().includes(needle)) : [];
  const browseRows = children(folderId);
  const quickRow = (folder: Folder) => <button key={folder.id} type="button" className="fp-quick-row" data-fp-choice data-fp-mode="quick" data-folder={folder.id}
    aria-label={`直接收藏到「${path(folder.id)}」`} onClick={() => save(folder.id)}>
    <NextIcon name="star" /><span>{path(folder.id)}</span>
  </button>;

  return <section ref={stageRef} className="gpui-align-stage next-stage fs-stage fp-stage" aria-label="点击选择收藏夹设计预览">
    <NextTitlebar view="clipboard" onView={() => {}} paused={false} onPausedChange={() => {}} search={{ view: "clipboard", query: "", onQuery: () => {} }} />
    <div className="fs-toolbar"><NextIcon name="clipboard" /><span>剪贴板</span><span className="fs-count">已选 {selected.length} 项</span>
      <label className="fs-multi"><input type="checkbox" checked={selected.length === HISTORY.length}
        onChange={(event) => setSelected(event.target.checked ? HISTORY.map((item) => item.id) : ["note"])} />多选 3 项</label></div>
    <div className="fs-history">{HISTORY.map((item, index) => <article key={item.id} className={`fs-history-row${selected.includes(item.id) ? " is-selected" : ""}`}>
      <label className="fs-selection"><input type="checkbox" checked={selected.includes(item.id)} aria-label={`选择${item.kind}条目`}
        onChange={(event) => setSelected((current) => event.target.checked ? [...current, item.id] : current.filter((id) => id !== item.id))} /></label>
      <div className="fs-history-body"><span className="fs-kind"><NextIcon name={item.icon} size={13} />{item.kind}</span><p>{item.title}</p></div>
      {index === 0 && <div className="fs-item-actions"><button type="button" title="复制"><NextIcon name="copy" /></button><button type="button" title="置顶"><NextIcon name="pin-top" /></button>
        <button ref={triggerRef} type="button" className={`fp-trigger${open ? " is-open" : ""}`} disabled={!selected.length}
          title={open ? "关闭收藏夹选择" : "选择收藏夹"} aria-label={open ? "关闭收藏夹选择" : "选择收藏夹"} aria-haspopup="dialog" aria-expanded={open}
          onClick={() => open ? close(true) : show()}
          onKeyDown={(event) => {
            if (event.repeat && ["Enter", " "].includes(event.key)) event.preventDefault();
            if (event.key === "ArrowDown") { event.preventDefault(); show(true); }
          }}><NextIcon name="star" /></button></div>}
    </article>)}</div>
    <div className="fs-feedback" role="status" aria-live="polite">{saved ? <><NextIcon name="star" /><span>已收藏{saved.count > 1 ? ` ${saved.count} 项` : ""}到「{path(saved.id)}」</span>
      <button type="button" onClick={() => { setRecent(saved.previous); setSaved(undefined); setUndone(true); }}>撤销</button></> : undone ? <span>已撤销收藏</span> : null}</div>
    <footer className="fs-footer"><span>{HISTORY.length} 条</span><span /><button type="button" title="添加"><NextIcon name="plus" /></button><button type="button" title="列表设置"><NextIcon name="sliders" /></button></footer>

    {open && <div ref={popupRef} className="fp-popup" role="dialog" aria-label={`选择收藏夹，已选 ${source.length} 项`} data-side={placement.side}
      style={{ left: placement.left, top: placement.top, width: placement.width, height: placement.height }} onKeyDown={menuKeys}>
      <header className="fp-heading"><NextIcon name="star" /><strong>选择收藏夹</strong><span>{source.length} 项</span><button type="button" aria-label="关闭收藏夹选择" title="关闭" onClick={() => close(true)}><NextIcon name="close" size={14} /></button></header>
      <label className="fp-search"><NextIcon name="search" size={14} /><input ref={inputRef} value={query} placeholder="搜索文件夹或路径" aria-label="搜索收藏文件夹"
        onChange={(event) => { setQuery(event.target.value); if (bodyRef.current) bodyRef.current.scrollTop = 0; }}
        onCompositionStart={() => { composing.current = true; }} onCompositionEnd={() => { composing.current = false; }} />
        {query && <button type="button" aria-label="清空目录搜索" onClick={() => { setQuery(""); inputRef.current?.focus(); }}><NextIcon name="close" size={12} /></button>}</label>
      {folderId && <nav className="fp-breadcrumbs" aria-label="当前收藏夹路径">
        {folderId && <button type="button" className="fp-back" aria-label="返回上一级收藏夹" title="返回上一级" onClick={() => navigate(BY_ID.get(folderId)?.parent, folderId)}><NextIcon name="chevron-left" size={14} /></button>}
        <button type="button" aria-current={!folderId ? "location" : undefined} onClick={() => navigate()}>全部收藏夹</button>
        {ancestors(folderId).map((folder) => <span key={folder.id}><NextIcon name="chevron-right" size={11} /><button type="button" aria-current={folder.id === folderId ? "location" : undefined} onClick={() => navigate(folder.id)}>{folder.name}</button></span>)}
      </nav>}
      <div ref={bodyRef} className="fp-body">
        {needle ? <section className="fp-quick-section" aria-label="搜索结果，点击直接收藏"><div className="fp-section-label">搜索结果 · 点击直接收藏</div>
          {results.length ? results.map(quickRow) : <p className="fp-empty">未找到文件夹</p>}</section>
          : <>{!folderId && <section className="fp-quick-section" aria-label="快速收藏到"><div className="fp-section-label">快速收藏到</div>{recent.map((id) => quickRow(BY_ID.get(id)!))}</section>}
            <section className="fp-browse-section" aria-label="浏览文件夹"><div className="fp-section-label">{folderId ? "子文件夹" : "浏览文件夹"}</div>
              {browseRows.length ? browseRows.map((folder) => <button key={folder.id} type="button" className="fp-browse-row" data-fp-choice data-fp-mode="browse" data-folder={folder.id}
                aria-label={`进入文件夹「${path(folder.id)}」`} onClick={() => navigate(folder.id)}><NextIcon name="folder-closed" /><span>{folder.name}</span><NextIcon name="chevron-right" size={14} /></button>)
                : <p className="fp-empty">没有子文件夹</p>}
            </section></>}
      </div>
      {folderId && <footer className="fp-destination"><div className="fp-destination-label">当前文件夹</div>
        {folderId && <div className="fp-destination-path">{path(folderId)}</div>}
        <button ref={submitRef} type="button" className="fp-submit" disabled={!folderId} onClick={() => { if (folderId) save(folderId); }}><NextIcon name="star" /><span>收藏到此处</span></button>
      </footer>}
    </div>}
  </section>;
}
