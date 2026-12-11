import { useEffect, useRef, useState, type CSSProperties, type PointerEvent as ReactPointerEvent, type ReactNode } from "react";
import tokens from "../../../ui-design/clip-main.tokens.json";
import type { GpuiAlignmentHistoryListProps } from "./GpuiAlignmentHistoryList";
import { NextIcon } from "./GpuiAlignmentNextStage";
import { GpuiEditorContent } from "./GpuiEditorContent";
import { GpuiEditorProperties, type GpuiEditorPropertyGroup } from "./GpuiEditorProperties";
import { GpuiAlignmentLanStage, type LanScenario } from "./GpuiAlignmentLanStage";
import { EDITOR_EXTRA_SAMPLES, editorDraftForSample, editorPresentation, editorProperties,
  editorSampleFromItem, editorTextStats, type EditorDraft, type EditorSample } from "./gpuiEditorSamples";
import "./GpuiAlignmentEditorStage.css";

type Item = GpuiAlignmentHistoryListProps["items"][number];
type ClipboardPreview = {
  items: Item[];
  onSelected: GpuiAlignmentHistoryListProps["onSelected"];
  onOpenEditor: (id?: string) => void;
  editorOpen: boolean;
  onToggleEditor: () => void;
  lanOpen: boolean;
  onToggleLan: () => void;
};
type Props = {
  items: Item[];
  selectedId?: string;
  onSelected: (id: string) => void;
  sampleId?: string;
  onSample: (id: string) => void;
  width: number;
  height: number;
  editorWidth: number;
  onEditorWidth: (width: number) => void;
  onHeight: (height: number) => void;
  bare: boolean;
  assetUrl: (name: string) => string;
  renderClipboard: (preview: ClipboardPreview) => ReactNode;
  initialPanel?: "editor" | "lan";
  lanScenario?: LanScenario;
  onOpenConnections?: () => void;
};
type EditorStyle = CSSProperties & Record<`--gpui-${string}`, string>;

function propertyGroups(sample: EditorSample, draft: EditorDraft): GpuiEditorPropertyGroup[] {
  // A real text edit converts HTML to text. Merely viewing the text tab never does.
  const effectiveSample = sample.kind === "HtmlClipItem" && !draft.html
    ? { ...sample, sourceUrl: undefined } : sample;
  const rows = editorProperties(effectiveSample, draft).filter((row) => row.label !== "文本统计" || sample.kind === "TextClipItem");
  return [
    { label: "条目信息", rows: rows.filter((row) => !["条目 ID", "来源应用", "来源页面", "创建时间"].includes(row.label)) },
    { label: "来源与时间", rows: rows.filter((row) => ["来源应用", "来源页面", "创建时间"].includes(row.label)) },
    { label: "标识", rows: [...rows.filter((row) => row.label === "条目 ID"), { label: "原始类型", value: sample.kind, mono: true }] }
  ].filter((group) => group.rows.length);
}

/** Fixture-only preview of two native windows. All edits remain in this component. */
export function GpuiAlignmentEditorStage({
  items, selectedId, onSelected, sampleId, onSample, width, height, editorWidth, onEditorWidth, onHeight, bare, assetUrl, renderClipboard,
  initialPanel = "editor", lanScenario = "ready", onOpenConnections
}: Props): JSX.Element {
  const [open, setOpen] = useState(true);
  const [sidePanel, setSidePanel] = useState(initialPanel);
  const [lanVisited, setLanVisited] = useState(initialPanel === "lan");
  const editorActive = open && sidePanel === "editor";
  const [drafts, setDrafts] = useState<Record<string, EditorDraft>>({});
  const [saved, setSaved] = useState<Record<string, EditorDraft>>({});
  const [closeBlocked, setCloseBlocked] = useState(false);
  const [properties, setProperties] = useState(false);
  const [liveSize, setLiveSize] = useState<{ editorWidth: number; height: number } | null>(null);
  const [offset, setOffset] = useState({ x: 0, y: 0 });
  const [moving, setMoving] = useState(false);
  const canvasRef = useRef<HTMLDivElement>(null);
  const clipboardRef = useRef<HTMLDivElement>(null);
  const moveRef = useRef<{ pointerId: number; x: number; y: number; initialX: number; initialY: number;
    minX: number; maxX: number; minY: number; maxY: number } | null>(null);
  const selectedItem = items.find((row) => row.id === selectedId);
  const item = EDITOR_EXTRA_SAMPLES.find((row) => row.id === sampleId)
    ?? (selectedItem ? editorSampleFromItem(selectedItem) : undefined);
  const presentation = item ? editorPresentation(item) : undefined;
  const draft = item ? drafts[item.id] ?? saved[item.id] ?? editorDraftForSample(item) : undefined;
  const committed = item ? saved[item.id] ?? editorDraftForSample(item) : undefined;
  const dirty = !!draft && JSON.stringify(draft) !== JSON.stringify(committed);
  const activeDraft = useRef<{ item?: EditorSample; draft?: EditorDraft; open: boolean;
    sendLanItem?: (id: string) => void }>();
  // Search/category changes can replace the selection without a row click.
  // Apply the same leave policy to that transition, using the last visible draft.
  useEffect(() => {
    const previous = activeDraft.current;
    activeDraft.current = { item, draft, open: editorActive && !!item && !!draft, sendLanItem: previous?.sendLanItem };
    const previousItem = previous?.item;
    const previousDraft = previous?.draft;
    if (!previous?.open || !previousItem || !previousDraft || previousItem.id === item?.id) return;
    if (previousItem.target === "history") {
      setSaved((current) => ({ ...current, [previousItem.id]: previousDraft }));
    } else {
      setDrafts((current) => { const next = { ...current }; delete next[previousItem.id]; return next; });
    }
  });
  const currentEditorWidth = liveSize?.editorWidth ?? editorWidth;
  const currentHeight = liveSize?.height ?? height;
  const style: EditorStyle = {};
  for (const [key, value] of Object.entries(tokens.editorDock)) style[`--gpui-editor-${key}`] = `${value}px`;
  style["--gpui-editor-width"] = `${currentEditorWidth}px`;
  style["--gpui-editor-totalWidth"] = `${width + (open ? currentEditorWidth : 0)}px`;
  style["--gpui-height"] = `${currentHeight}px`;

  const save = () => {
    setCloseBlocked(false);
    if (item && draft) setSaved((current) => ({ ...current, [item.id]: { ...draft, filePaths: [...draft.filePaths] } }));
  };
  const close = () => { save(); setOpen(false); };
  const leaveItem = () => {
    if (item?.target === "history") save();
    else if (item) setDrafts((current) => { const next = { ...current }; delete next[item.id]; return next; });
  };
  const select: GpuiAlignmentHistoryListProps["onSelected"] = (id, event, plainPointerGesture) => {
    if (editorActive) leaveItem();
    onSelected(id);
    // Ctrl/Shift and keyboard navigation keep their selection behavior. The
    // first click sends once; the second click of a double-click only selects.
    if (open && sidePanel === "lan" && plainPointerGesture && event?.button === 0 && event.detail === 1
      && !event.ctrlKey && !event.shiftKey && !event.altKey && !event.metaKey) {
      activeDraft.current?.sendLanItem?.(id);
    }
  };
  const registerLanSender = (sendLanItem?: (id: string) => void) => {
    activeDraft.current = { ...activeDraft.current, open: activeDraft.current?.open ?? false, sendLanItem };
  };
  const openEditor = (id?: string) => { if (id && (id !== selectedId || sampleId)) select(id); setSidePanel("editor"); setOpen(true); };
  const toggleEditor = () => {
    if (!editorActive) { setSidePanel("editor"); setOpen(true); setCloseBlocked(false); }
    else if (dirty) setCloseBlocked(true);
    else { setOpen(false); setCloseBlocked(false); }
  };
  const toggleLan = () => {
    if (open && sidePanel === "lan") { setOpen(false); return; }
    if (editorActive && dirty) { setCloseBlocked(true); return; }
    if (currentHeight < tokens.lanDockProposal.minHeight) onHeight(tokens.lanDockProposal.minHeight);
    setLanVisited(true); setSidePanel("lan"); setOpen(true); setCloseBlocked(false);
  };
  const closeLan = () => {
    setOpen(false);
    window.requestAnimationFrame(() => clipboardRef.current?.querySelector<HTMLButtonElement>('button[aria-label="局域网互传"]')?.focus());
  };
  const updateDraft = (change: Partial<EditorDraft>) => {
    if (!item || !draft) return;
    setDrafts((current) => ({ ...current, [item.id]: { ...draft, ...change } }));
  };

  const startResize = (edge: "right" | "bottom") => (event: ReactPointerEvent<HTMLSpanElement>) => {
    event.preventDefault();
    event.stopPropagation();
    const handle = event.currentTarget;
    handle.setPointerCapture(event.pointerId);
    const start = { x: event.clientX, y: event.clientY, editorWidth: currentEditorWidth, height: currentHeight };
    let latest = { editorWidth: currentEditorWidth, height: currentHeight };
    const move = (next: PointerEvent) => {
      latest = {
        editorWidth: edge === "right" ? Math.round(Math.max(tokens.editorDock.minWidth,
          Math.min(tokens.editorDock.maxWidth, start.editorWidth + next.clientX - start.x))) : start.editorWidth,
        height: edge === "bottom" ? Math.round(Math.max(sidePanel === "lan" || initialPanel === "lan" ? tokens.lanDockProposal.minHeight : 250, Math.min(1600, start.height + next.clientY - start.y))) : start.height
      };
      setLiveSize(latest);
    };
    const finish = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", finish);
      handle.removeEventListener("pointercancel", finish);
      if (edge === "right") onEditorWidth(latest.editorWidth); else onHeight(latest.height);
      setLiveSize(null);
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", finish);
    handle.addEventListener("pointercancel", finish);
  };

  const startMove = (event: ReactPointerEvent<HTMLDivElement>) => {
    const target = event.target as HTMLElement;
    const canvas = canvasRef.current;
    if (bare || event.button !== 0 || !canvas || !target.closest(".next-titlebar, .gpui-editor-header, .lan-caption")
      || target.closest("button, input, textarea, select, a, label")) return;
    const bounds = event.currentTarget.getBoundingClientRect();
    const area = canvas.getBoundingClientRect();
    moveRef.current = { pointerId: event.pointerId, x: event.clientX, y: event.clientY,
      initialX: offset.x, initialY: offset.y,
      minX: offset.x + area.left - bounds.left, maxX: offset.x + area.right - bounds.right,
      minY: offset.y + area.top - bounds.top, maxY: offset.y + area.bottom - bounds.bottom };
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    setMoving(true);
  };
  const move = (event: ReactPointerEvent<HTMLDivElement>) => {
    const current = moveRef.current;
    if (!current || current.pointerId !== event.pointerId) return;
    setOffset({ x: Math.max(current.minX, Math.min(current.maxX, current.initialX + event.clientX - current.x)),
      y: Math.max(current.minY, Math.min(current.maxY, current.initialY + event.clientY - current.y)) });
  };
  const finishMove = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (moveRef.current?.pointerId !== event.pointerId) return;
    moveRef.current = null;
    setMoving(false);
    if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
  };

  const windows = <div className={`gpui-align-window gpui-editor-windows${open ? " is-docked" : ""}${moving ? " is-moving" : ""}`}
    style={{ transform: `translate(${offset.x}px, ${offset.y}px)` }}
    onPointerDown={startMove} onPointerMove={move} onPointerUp={finishMove} onPointerCancel={finishMove}
    onLostPointerCapture={finishMove}>
    <div className="gpui-align-window gpui-editor-main" ref={clipboardRef}>
      {renderClipboard({ items: items.map((row) => saved[row.id] ? { ...row, ...saved[row.id] } : row), onSelected: select, onOpenEditor: openEditor,
        editorOpen: editorActive, onToggleEditor: toggleEditor, lanOpen: open && sidePanel === "lan", onToggleLan: toggleLan })}
    </div>
    {editorActive && <section className="gpui-align-window gpui-editor-window" aria-label="右侧吸附的剪贴板编辑窗口"
      onKeyDown={(event) => { if (event.key === "Escape" && !event.nativeEvent.isComposing) { event.stopPropagation(); close(); } }}>
      <header className="gpui-editor-header">
        <NextIcon name={presentation?.icon ?? "clipboard"} />
        <strong>编辑{presentation ? ` · ${presentation.label}` : ""}</strong>
        {item && <span className="gpui-editor-target">{item.target === "favorite" ? "收藏" : "历史"}</span>}
        <span className="gpui-align-title-drag" />
        <button type="button" className="gpui-editor-close" aria-label="关闭编辑窗口" title="关闭编辑窗口" onClick={close}><NextIcon name="close" /></button>
      </header>
      <nav className="gpui-editor-page-tabs" aria-label="编辑页面">
        <button type="button" aria-pressed={!properties} className={!properties ? "is-active" : ""} onClick={() => setProperties(false)}>内容</button>
        <button type="button" aria-pressed={properties} className={properties ? "is-active" : ""} onClick={() => setProperties(true)}>属性</button>
      </nav>
      {item && draft && presentation ? <>
        <div className="gpui-editor-content" hidden={properties}>
          <label className="gpui-editor-field"><span>标题</span><input value={draft.title} aria-label="标题" placeholder="为条目添加标题"
            onChange={(event) => updateDraft({ title: event.target.value,
              ...(item.kind === "LinkClipItem" ? { linkTitle: event.target.value } : {}) })} /></label>
          <GpuiEditorContent key={item.id} sample={item} draft={draft} onChange={updateDraft} assetUrl={assetUrl} />
        </div>
        {properties && <GpuiEditorProperties kindLabel={presentation.label} icon={presentation.icon}
          summary={draft.title.trim() ? draft.title : "未命名条目"} groups={propertyGroups(item, draft)} />}
        </> : <div className="gpui-editor-empty"><NextIcon name="clipboard" /><p>选择一个条目开始编辑</p></div>}
      <footer className="gpui-editor-footer">
        <span className={`gpui-editor-save-state${dirty ? " is-dirty" : ""}`} role="status">
          {item && <><i />{dirty ? closeBlocked ? "请先保存再关闭" : "未保存" : "已保存"}</>}
          {draft && presentation?.mode === "text" && <small>{editorTextStats(draft.text).characters} 字符</small>}
        </span>
        <button type="button" onClick={item?.target === "favorite" ? () => { leaveItem(); setOpen(false); } : close}>
          {item?.target === "favorite" ? "取消" : "关闭"}</button>
        <button type="button" className="is-primary" disabled={!item || !dirty} onClick={save}>保存</button>
      </footer>
      <span className="gpui-align-resize gpui-align-resize--right" onPointerDown={startResize("right")} aria-hidden />
    </section>}
    {lanVisited && <div className="gpui-align-window gpui-editor-lan-window" hidden={!open || sidePanel !== "lan"}>
      <GpuiAlignmentLanStage key={lanScenario} scenario={lanScenario} docked visible={open && sidePanel === "lan"} dragItems={items.map((row) => saved[row.id] ? { ...row, ...saved[row.id] } : row)} onClose={closeLan} onHistorySender={registerLanSender} onOpenConnections={onOpenConnections} />
      <span className="gpui-align-resize gpui-align-resize--right" onPointerDown={startResize("right")} aria-hidden />
    </div>}
    <span className="gpui-align-resize gpui-align-resize--bottom" onPointerDown={startResize("bottom")} aria-hidden />
  </div>;

  return <div className={`gpui-editor-stage${bare ? " is-bare" : " gpui-align-desktop"}`} style={style}>
    {bare ? windows : <div ref={canvasRef} className="gpui-align-preview-canvas">{windows}</div>}
    {!bare && <div className="gpui-align-window-sizes gpui-editor-preview-controls">
      {sidePanel === "editor" && <label>编辑样例 <select aria-label="编辑样例" value={sampleId ?? ""} onChange={(event) => {
        leaveItem(); onSample(event.target.value); setSidePanel("editor"); setOpen(true);
      }}><option value="">跟随左侧选中项</option>
        {EDITOR_EXTRA_SAMPLES.map((row) => <option key={row.id} value={row.id}>
          {row.target === "favorite" ? "收藏" : "历史"} · {editorPresentation(row).label}{row.id === "editor-history-command" ? "（只读内容）" : ""}
        </option>)}
      </select></label>}
      <span>剪贴板 {width} × {currentHeight} · {sidePanel === "lan" ? "互传" : "编辑"} {currentEditorWidth} × {currentHeight}</span>
      {!open && <button type="button" onClick={() => setOpen(true)}>重新打开{sidePanel === "lan" ? "互传" : "编辑"}</button>}
      <small>{sidePanel === "lan" ? "互传打开时，点击左侧条目或拖入右侧会话直接发送；点击设备名称切换接收方。" : "点击左侧条目跟随编辑，或切换类型样例。"}拖右边调宽，拖底边同时调高；仅操作本页固定样例。</small>
    </div>}
  </div>;
}
