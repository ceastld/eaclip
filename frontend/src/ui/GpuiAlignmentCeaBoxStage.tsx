import { useEffect, useId, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent } from "react";
import tokens from "../../../ui-design/clip-main.tokens.json";
import { NextIcon, OverlayScrollArea, type NextIconName } from "./GpuiAlignmentNextStage";
import { filterCeaBoxPreviewItems, type CeaBoxPreviewItem, type CeaBoxPreviewSource } from "./ceaboxPreviewModel";
import "./GpuiAlignmentCeaBoxStage.css";

type Props = {
  query: string;
  onQuery: (value: string, composing?: boolean) => void;
  previewState: "ready" | "empty" | "loading" | "error";
};

const sources: readonly { id: CeaBoxPreviewSource; label: string }[] = [
  { id: "all", label: "全部" },
  { id: "favorite", label: "收藏" },
  { id: "clipboard", label: "剪贴板" },
  { id: "action", label: "动作" }
];
const sourceLabels = { favorite: "收藏", clipboard: "剪贴板", action: "动作" } as const;
const itemIcons: Record<CeaBoxPreviewItem["kind"], NextIconName> = {
  text: "text", link: "link", file: "file", image: "image", code: "code", action: "play"
};

function MatchText({ text, query }: { text: string; query: string }): JSX.Element {
  const terms = query.trim().split(/\s+/).filter(Boolean);
  if (!terms.length) return <>{text}</>;
  const escaped = terms.map((term) => term.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  const pattern = new RegExp(`(${escaped.join("|")})`, "gi");
  const parts = text.split(pattern);
  return <>{parts.map((part, index) => index % 2 === 1
    ? <mark key={index}>{part}</mark> : part)}</>;
}

const actionLabel = (item: CeaBoxPreviewItem | undefined) => item?.source === "action"
  ? "运行" : item?.source === "favorite" && item.kind === "link" ? "打开" : "粘贴";

/** A local design proposal. Every result and action stays inside the fixture. */
export function GpuiAlignmentCeaBoxStage({ query, onQuery, previewState }: Props): JSX.Element {
  const [source, setSource] = useState<CeaBoxPreviewSource>("all");
  const [selectedId, setSelectedId] = useState<string>();
  const [pinned, setPinned] = useState(false);
  const [closed, setClosed] = useState(false);
  const [feedback, setFeedback] = useState<{ text: string; sequence: number }>();
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLUListElement>(null);
  const composingRef = useRef(false);
  const sequenceRef = useRef(0);
  const id = useId().replace(/:/g, "");
  const listId = `${id}-results`;
  const results = useMemo(() => previewState === "ready" ? filterCeaBoxPreviewItems(query, source) : [], [query, source, previewState]);
  const selected = results.find((item) => item.id === selectedId) ?? results[0];

  useEffect(() => { setSelectedId(undefined); setFeedback(undefined); listRef.current?.scrollTo({ top: 0 }); }, [query, source, previewState]);
  useEffect(() => { if (!closed) inputRef.current?.focus({ preventScroll: true }); }, [closed]);
  useEffect(() => {
    if (selected) listRef.current?.querySelector<HTMLElement>(`[data-ceabox-id="${selected.id}"]`)?.scrollIntoView({ block: "nearest" });
  }, [selected, closed]);
  useEffect(() => {
    if (!feedback) return;
    const timer = window.setTimeout(() => setFeedback(undefined), 2200);
    return () => window.clearTimeout(timer);
  }, [feedback]);

  const run = (item: CeaBoxPreviewItem | undefined) => {
    if (!item || composingRef.current) return;
    setSelectedId(item.id);
    setFeedback({ text: `已${actionLabel(item)}「${item.title}」`, sequence: ++sequenceRef.current });
    inputRef.current?.focus({ preventScroll: true });
  };
  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (composingRef.current || event.nativeEvent.isComposing || event.keyCode === 229 || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    if (event.key === "Escape") {
      event.preventDefault();
      setClosed(true);
      return;
    }
    if (event.target instanceof HTMLElement && event.target.closest("button")) return;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (!results.length) return;
      const index = selected ? results.indexOf(selected) : -1;
      setSelectedId(results[(index + (event.key === "ArrowDown" ? 1 : -1) + results.length) % results.length].id);
    } else if (event.key === "Enter") {
      event.preventDefault();
      if (!event.repeat) run(selected);
    } else if (event.key === "Tab" && !event.shiftKey && event.target === inputRef.current && selected) {
      event.preventDefault();
      if (!event.repeat) run(selected);
    } else if (event.key === "PageUp" || event.key === "PageDown") {
      event.preventDefault();
      if (!results.length) return;
      const index = selected ? results.indexOf(selected) : 0;
      setSelectedId(results[Math.max(0, Math.min(results.length - 1, index + (event.key === "PageDown" ? 8 : -8)))].id);
    }
  };
  const style: CSSProperties = Object.fromEntries(Object.entries(tokens.ceaboxProposal)
    .map(([key, value]) => [`--ceabox-${key}`, `${value}px`]));

  if (closed) return <section className="gpui-align-stage ceabox-stage ceabox-stage--closed" style={style}
    data-gpui-alignment-stage="ceabox" aria-label="CeaBox 设计预览已收起">
    <span className="ceabox-closed-brand">CeaBox</span>
    <button type="button" onClick={() => setClosed(false)}>重新打开</button>
  </section>;

  return <section className="gpui-align-stage ceabox-stage" style={style} data-gpui-alignment-stage="ceabox"
    aria-label="CeaBox 聚合搜索设计预览" onKeyDown={onKeyDown}>
    <header className="ceabox-caption ceabox-query">
      <span className="ceabox-drag-handle" title="拖动 CeaBox 窗口"><NextIcon name="search" size={16} /></span>
      <input ref={inputRef} aria-label="聚合搜索" role="combobox" aria-autocomplete="list" aria-expanded={results.length > 0}
        aria-controls={listId} aria-activedescendant={selected ? `${id}-${selected.id}` : undefined} value={query}
        placeholder="搜索收藏、剪贴板、动作…" autoComplete="off" spellCheck={false}
        onChange={(event) => onQuery(event.target.value, composingRef.current)}
        onCompositionStart={() => { composingRef.current = true; }}
        onCompositionEnd={(event) => { composingRef.current = false; onQuery(event.currentTarget.value); }} />
      {query && <button className="ceabox-clear" type="button" aria-label="清空搜索" title="清空搜索"
        onClick={() => { onQuery(""); inputRef.current?.focus(); }}><span className="ceabox-clear-icon"><NextIcon name="close" size={10} /></span></button>}
      <div className="ceabox-window-actions">
        <button type="button" aria-label="固定窗口" aria-pressed={pinned} title={pinned ? "取消固定" : "固定窗口"}
          className={pinned ? "is-pinned" : undefined} onClick={() => setPinned(!pinned)}><NextIcon name="pin" size={13} /></button>
        <button type="button" aria-label="关闭 CeaBox" title="关闭（Esc）" onClick={() => setClosed(true)}><NextIcon name="close" size={13} /></button>
      </div>
    </header>

    <div className="ceabox-sourcebar">
      <div className="ceabox-source-tabs" role="group" aria-label="搜索来源">
        {sources.map((tab) => <button key={tab.id} type="button" aria-pressed={source === tab.id}
          onClick={() => { setSource(tab.id); inputRef.current?.focus({ preventScroll: true }); }}>{tab.label}</button>)}
      </div>
      {(source === "all" || source === "favorite") && <span className="ceabox-favorite-priority" title="同等匹配时收藏优先">
        <NextIcon name="star" size={11} /><span>收藏优先</span>
      </span>}
    </div>

    <div className={`ceabox-results${query.trim() ? " has-query" : ""}`}>
      {!query.trim() && results.length > 0 && <div className="ceabox-list-caption">常用与最近</div>}
      <OverlayScrollArea>
        <ul ref={listRef} id={listId} className="gpui-align-list ceabox-list" role="listbox" aria-label="聚合搜索结果">
          {results.map((item) => <li key={item.id} id={`${id}-${item.id}`} role="option" aria-selected={item.id === selected?.id}
            data-ceabox-id={item.id} data-ceabox-source={item.source} tabIndex={-1}
            className={`ceabox-row source-${item.source} kind-${item.kind}${item.id === selected?.id ? " is-selected" : ""}`}
            onPointerMove={(event) => { if (event.movementX || event.movementY) setSelectedId(item.id); }}
            onMouseDown={(event) => event.preventDefault()} onClick={() => run(item)}>
            <span className="ceabox-item-icon"><NextIcon name={itemIcons[item.kind]} size={tokens.ceaboxProposal.iconSize} /></span>
            <span className="ceabox-item-copy">
              <span className="ceabox-item-title"><MatchText text={item.title} query={query} /></span>
              <span className="ceabox-item-meta">
                <span className={`ceabox-item-source${item.source === "favorite" ? " is-favorite" : ""}`}>
                  {item.source === "favorite" && <NextIcon name="star" size={10} />}{sourceLabels[item.source]}
                </span>
                <span className="ceabox-meta-divider">·</span>
                <span className="ceabox-item-context">{item.source === "action" ? item.context : item.context || item.subtitle}</span>
              </span>
            </span>
            <span className="ceabox-item-tail">
              <span className="ceabox-item-time">{item.source === "clipboard" ? item.time : item.source === "favorite" ? item.kind === "link" ? "链接" : item.kind === "file" ? "文件" : "" : ""}</span>
              <span className="ceabox-return" aria-hidden>↵</span>
            </span>
          </li>)}
        </ul>
        {results.length === 0 && <div className={`ceabox-empty${previewState === "error" ? " is-error" : ""}`} role="status">
          {previewState === "loading" ? <><span className="ceabox-loading" /><strong>正在搜索…</strong></>
            : previewState === "error" ? <><NextIcon name="refresh" size={22} /><strong>搜索暂不可用</strong><span>请稍后重试</span></>
              : <><NextIcon name="search" size={25} /><strong>{query.trim() ? "没有找到匹配内容" : "还没有常用内容"}</strong>
                <span>{query.trim() ? "换个关键词，或试试其他来源" : "输入关键词搜索收藏、剪贴板和动作"}</span>
                {query && <button type="button" onClick={() => { onQuery(""); inputRef.current?.focus(); }}>清空搜索</button>}</>}
        </div>}
      </OverlayScrollArea>
      {feedback && <div className="ceabox-feedback" role="status" key={feedback.sequence}><span className="ceabox-feedback-check">✓</span><span className="ceabox-feedback-text">{feedback.text}</span></div>}
    </div>

    <footer className="ceabox-footer">
      <span className="ceabox-result-count" aria-live="polite">{previewState === "loading" ? "搜索中" : `${results.length} 个${query.trim() ? "结果" : "条目"}`}</span>
      <span className="ceabox-footer-spacer" />
      <span className="ceabox-keyboard-hint"><kbd>↑</kbd><kbd>↓</kbd><span>选择</span></span>
      <span className="ceabox-footer-separator" />
      <button type="button" className="ceabox-primary-action" disabled={!selected} onClick={() => run(selected)}>
        <span>{actionLabel(selected)}</span><kbd>↵</kbd>
      </button>
    </footer>
  </section>;
}
