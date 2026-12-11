import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type PointerEvent as ReactPointerEvent } from "react";
import fixtureData from "../../../ui-design/clip-main.fixture.json";
import { GpuiAlignmentHistoryList } from "./GpuiAlignmentHistoryList";
import { NextIcon, NextTitlebar, nextStageStyle } from "./GpuiAlignmentNextStage";
import "./GpuiAlignmentHistoryList.css";
import "./GpuiAlignmentDragPreviewStage.css";

// 2026-10-27 proposal: what follows the pointer when an item is dragged out.
// The preview is its own popup in the product, so here it is drawn on the
// simulated desktop, never clipped by the clipboard window. Fixed samples only.
const DESKTOP = { width: 1180, height: 620 };
const CLIP = { left: 24, top: 24, width: 360, height: 572 };
const TARGET = { left: 470, top: 70, width: 660, height: 440 };
const START_DISTANCE = 4;
const LABEL_OFFSET = { x: 14, y: 18 };

type Style = "snapshot" | "card" | "label";
type Over = "self" | "target" | "desktop";
type Item = Omit<(typeof fixtureData.items)[number], "filePaths"> & { filePaths: string[]; subIndex: number };
type Rect = { left: number; top: number; width: number; height: number };
type Drag = {
  item: Item;
  origin: Rect;
  grab: { x: number; y: number };
  x: number;
  y: number;
  over: Over;
  phase: "drag" | "return" | "drop";
};
type Inserted = { key: number; item: Item; count: number };

const ITEMS: Item[] = fixtureData.items
  .map((item, index) => ({ ...item, filePaths: [...item.filePaths], subIndex: index }))
  .sort((a, b) => Number(b.isTop) - Number(a.isTop) || b.createTime.localeCompare(a.createTime) || a.subIndex - b.subIndex);

function inside(rect: Rect, x: number, y: number): boolean {
  return x >= rect.left && x < rect.left + rect.width && y >= rect.top && y < rect.top + rect.height;
}

function kindLabel(item: Item): string {
  if (item.kind === "ImageClipItem") return "图片";
  if (item.kind === "FileClipItem") return `${item.filePaths.length} 个文件`;
  if (item.kind === "HtmlClipItem") return "富文本";
  return /^https?:\/\//.test(item.text) ? "链接" : "文本";
}

function oneLine(item: Item): string {
  return item.kind === "FileClipItem" ? item.filePaths.map((path) => path.split(/[\\/]/).pop()).join("、")
    : item.kind === "ImageClipItem" ? item.thumbnail?.label ?? "图片" : item.text.replace(/\s+/g, " ");
}

/** Copy one painted row into a detached list, like a browser drag image. */
function cloneRow(list: HTMLElement | null, id: string, into: HTMLElement | null): void {
  if (!into) return;
  const row = list?.querySelector<HTMLElement>(`[data-fixture-id="${id}"]`);
  if (!row) { into.replaceChildren(); return; }
  const copy = row.cloneNode(true) as HTMLElement;
  copy.removeAttribute("tabindex");
  copy.classList.remove("is-selected");
  into.replaceChildren(copy);
}

function Snapshot({ item, list, width, count, fade, opacity }: {
  item: Item; list: HTMLElement | null; width: number; count: number; fade: boolean; opacity: number;
}): JSX.Element {
  const rowRef = useRef<HTMLUListElement>(null);
  useLayoutEffect(() => cloneRow(list, item.id, rowRef.current), [list, item.id]);
  return <div className={`dpv-snapshot next-stage${fade ? " is-fade" : ""}`}
    style={{ ...nextStageStyle(), width, "--dpv-opacity": opacity } as CSSProperties}>
    {count > 2 && <span className="dpv-layer is-back" />}
    {count > 1 && <span className="dpv-layer" />}
    <ul ref={rowRef} className="gpui-align-list gpui-standard-list dpv-snapshot-row" aria-hidden />
    {count > 1 && <span className="dpv-count">{count}</span>}
  </div>;
}

function Card({ item, count, action, assetUrl }: {
  item: Item; count: number; action?: string; assetUrl: (name: string) => string;
}): JSX.Element {
  const link = /^https?:\/\//.test(item.text) && item.kind === "TextClipItem";
  const files = item.filePaths;
  return <div className="dpv-card-stack">
    {count > 2 && <span className="dpv-layer is-back" />}
    {count > 1 && <span className="dpv-layer" />}
    <div className={`dpv-card is-${item.kind === "ImageClipItem" ? "image" : item.kind === "FileClipItem" ? "files" : "text"}`}>
      <header className={action ? "is-action" : undefined}>
        {action ? <NextIcon name="plus" size={13} />
          : <NextIcon name={item.kind === "ImageClipItem" ? "image" : item.kind === "FileClipItem" ? "file" : link ? "link" : "text"} size={13} />}
        <span>{action ?? kindLabel(item)}{count > 1 ? ` · 共 ${count} 条` : ""}</span>
      </header>
      {item.kind === "ImageClipItem" && item.thumbnail
        ? <figure>
            <img src={assetUrl(item.thumbnail.asset)} alt="" draggable={false} />
            <figcaption>{item.thumbnail.width} × {item.thumbnail.height}</figcaption>
          </figure>
        : item.kind === "FileClipItem"
          ? <ul>{files.slice(0, 3).map((path) => <li key={path}><NextIcon name="file" size={14} /><span>{path.split(/[\\/]/).pop()}</span></li>)}
              {files.length > 3 && <li className="is-more">还有 {files.length - 3} 个</li>}</ul>
          : <p className={link ? "is-link" : undefined}>{item.text}</p>}
    </div>
    {count > 1 && <span className="dpv-count">{count}</span>}
  </div>;
}

function Label({ item, count, external }: { item: Item; count: number; external: boolean }): JSX.Element {
  return <div className="dpv-label">{external ? "复制" : "收藏"} · {oneLine(item)}{count > 1 ? ` (+${count - 1})` : ""}</div>;
}

export function GpuiAlignmentDragPreviewStage({ assetUrl }: { assetUrl: (name: string) => string }): JSX.Element {
  const [style, setStyle] = useState<Style>("snapshot");
  const [opacity, setOpacity] = useState(0.78);
  const [fade, setFade] = useState(true);
  const [multi, setMulti] = useState(false);
  const [drag, setDrag] = useState<Drag | null>(null);
  const [inserted, setInserted] = useState<Inserted[]>([]);
  const [list, setList] = useState<HTMLElement | null>(null);
  const desktopRef = useRef<HTMLDivElement>(null);
  const pending = useRef<{ item: Item; origin: Rect; grab: { x: number; y: number }; startX: number; startY: number } | null>(null);
  const dragRef = useRef<Drag | null>(null);
  const timer = useRef<number>();
  const count = multi ? 3 : 1;

  useEffect(() => { dragRef.current = drag; }, [drag]);
  useEffect(() => () => clearTimeout(timer.current), []);

  function local(event: { clientX: number; clientY: number }): { x: number; y: number } {
    const bounds = desktopRef.current!.getBoundingClientRect();
    return { x: event.clientX - bounds.left, y: event.clientY - bounds.top };
  }
  function overAt(x: number, y: number): Over {
    return inside(CLIP, x, y) ? "self" : inside(TARGET, x, y) ? "target" : "desktop";
  }

  function pointerDown(event: ReactPointerEvent<HTMLDivElement>): void {
    if (event.button !== 0 || drag) return;
    const target = event.target as HTMLElement;
    if (target.closest("button, input")) return;
    const row = target.closest<HTMLElement>("[data-fixture-id]");
    const item = ITEMS.find((entry) => entry.id === row?.dataset.fixtureId);
    if (!row || !item) return;
    const point = local(event);
    const bounds = row.getBoundingClientRect();
    const desktop = desktopRef.current!.getBoundingClientRect();
    const origin = { left: bounds.left - desktop.left, top: bounds.top - desktop.top, width: bounds.width, height: bounds.height };
    pending.current = { item, origin, grab: { x: point.x - origin.left, y: point.y - origin.top }, startX: point.x, startY: point.y };
    event.preventDefault();
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up, { once: true });
  }

  function move(event: PointerEvent): void {
    const point = local(event);
    const current = dragRef.current;
    if (current?.phase === "drag") {
      const next = { ...current, x: point.x, y: point.y, over: overAt(point.x, point.y) };
      dragRef.current = next;
      setDrag(next);
      return;
    }
    const start = pending.current;
    if (!start || Math.hypot(point.x - start.startX, point.y - start.startY) < START_DISTANCE) return;
    const next: Drag = { item: start.item, origin: start.origin, grab: start.grab, x: point.x, y: point.y, over: overAt(point.x, point.y), phase: "drag" };
    pending.current = null;
    dragRef.current = next;
    setDrag(next);
  }

  function up(): void {
    window.removeEventListener("pointermove", move);
    pending.current = null;
    const current = dragRef.current;
    if (!current || current.phase !== "drag") return;
    if (current.over === "target") {
      setInserted((rows) => [...rows, { key: Date.now(), item: current.item, count }]);
      setDrag({ ...current, phase: "drop" });
      timer.current = window.setTimeout(() => setDrag(null), 140);
    } else {
      // Cancelled: the preview glides back to where the item was picked up.
      setDrag({ ...current, phase: "return" });
      timer.current = window.setTimeout(() => setDrag(null), 220);
    }
  }

  const rowWidth = list?.querySelector("li")?.getBoundingClientRect().width ?? CLIP.width - 16;
  const ghostPosition = (current: Drag): CSSProperties => {
    if (style === "snapshot") {
      const back = current.phase === "return";
      return { left: back ? current.origin.left : current.x - current.grab.x, top: back ? current.origin.top : current.y - current.grab.y };
    }
    return current.phase === "return"
      ? { left: current.origin.left + 16, top: current.origin.top + 10 }
      : { left: current.x + LABEL_OFFSET.x, top: current.y + LABEL_OFFSET.y };
  };
  const ghost = (item: Item, width: number, external: boolean, action?: string) => style === "snapshot"
    ? <Snapshot item={item} list={list} width={width} count={count} fade={fade} opacity={opacity} />
    : style === "card" ? <Card item={item} count={count} action={action} assetUrl={assetUrl} />
    : <Label item={item} count={count} external={external} />;

  return <section className="dpv-design" aria-label="条目拖出预览设计舞台">
    <div className="dpv-toolbar">
      <div className="dpv-segmented" role="radiogroup" aria-label="预览样式">
        {([["snapshot", "整条快照（提案）"], ["card", "内容卡片（提案）"], ["label", "一行标签（当前）"]] as const).map(([value, label]) =>
          <button key={value} type="button" role="radio" aria-checked={style === value} className={style === value ? "is-active" : ""}
            onClick={() => setStyle(value)}>{label}</button>)}
      </div>
      {style === "snapshot" && <>
        <label className="dpv-range">不透明度 {Math.round(opacity * 100)}%
          <input type="range" min={0.5} max={0.95} step={0.01} value={opacity} onChange={(event) => setOpacity(Number(event.target.value))} />
        </label>
        <label><input type="checkbox" checked={fade} onChange={(event) => setFade(event.target.checked)} />底部渐隐</label>
      </>}
      <label><input type="checkbox" checked={multi} onChange={(event) => setMulti(event.target.checked)} />多选 3 条</label>
      {inserted.length > 0 && <button type="button" className="dpv-reset" onClick={() => setInserted([])}>清空记事本</button>}
      <span className="dpv-hint">从左侧列表按住任意条目拖到右侧「记事本」；松开在别处则取消，预览回到原位。</span>
    </div>

    <div ref={desktopRef} className={`dpv-desktop${drag?.phase === "drag" ? ` is-dragging is-over-${drag.over}` : ""}`}
      style={{ width: DESKTOP.width, height: DESKTOP.height }}>
      <section className="dpv-target" style={TARGET} aria-label="其它程序：记事本">
        <header><span className="dpv-app-icon" />会议纪要.txt - 记事本<i /></header>
        <div className={`dpv-doc${drag?.phase === "drag" && drag.over === "target" ? " is-drop" : ""}`}>
          <p>周会纪要 2026-10-27</p>
          <p>1. 拖出预览改为独立浮层，跨窗口显示。</p>
          <p>2. 待确认：拖出时显示整条条目还是内容卡片。</p>
          {inserted.map(({ key, item, count: rows }) => <div key={key} className="dpv-inserted">
            {item.kind === "ImageClipItem" && item.thumbnail
              ? <img src={assetUrl(item.thumbnail.asset)} alt={item.thumbnail.label} />
              : item.kind === "FileClipItem"
                ? <p>{item.filePaths.join("\n")}</p>
                : <p>{item.text}</p>}
            {rows > 1 && <small>（另 {rows - 1} 条样例省略）</small>}
          </div>)}
          <span className="dpv-caret" />
        </div>
      </section>

      <section className="dpv-window next-stage" style={{ ...CLIP, ...nextStageStyle() } as CSSProperties} aria-label="剪贴板窗口"
        onPointerDown={pointerDown}>
        <NextTitlebar view="clipboard" onView={() => {}} paused={false} onPausedChange={() => {}}
          search={{ view: "clipboard", query: "", onQuery: () => {} }} />
        <div ref={setList} className="dpv-list">
          <GpuiAlignmentHistoryList items={ITEMS} selectedId={drag?.item.id} onSelected={() => {}}
            previewState="ready" search={false} assetUrl={assetUrl} />
        </div>
      </section>

      {drag && <div className={`dpv-ghost is-${style} is-${drag.phase}`} style={ghostPosition(drag)} aria-hidden>
        {ghost(drag.item, drag.origin.width, drag.over !== "self", drag.over === "target" ? "复制到 记事本" : undefined)}
      </div>}
      {drag?.phase === "drag" && drag.over === "target" && style === "snapshot"
        && <span className="dpv-action" style={{ left: drag.x + 16, top: drag.y + 22 }}>＋ 复制到 记事本</span>}
    </div>

    <h3 className="dpv-heading">一览 · {style === "snapshot" ? "整条快照" : style === "card" ? "内容卡片" : "一行标签"}（放在其它程序上方的效果）</h3>
    <div className="dpv-gallery">
      {ITEMS.filter((item) => ["fixture-short", "fixture-long", "fixture-image", "fixture-files", "fixture-url"].includes(item.id)).map((item) =>
        <figure key={item.id} className="dpv-sample">
          <div className="dpv-sample-backdrop">
            <div className={`dpv-ghost is-static is-${style}`}>{ghost(item, rowWidth, true)}</div>
          </div>
          <figcaption>{kindLabel(item)}</figcaption>
        </figure>)}
    </div>

    <ul className="dpv-rules">
      <li><b>整条快照</b>：按住哪里就带着哪里走，预览就是条目本身（同尺寸、同排版），整体约 {Math.round(opacity * 100)}% 不透明，可选底部渐隐；多选叠两层并显示数量。像浏览器拖网页元素一样直观，图片条目直接带着缩略图。</li>
      <li><b>内容卡片</b>：不照搬行的元数据和按钮，只显示内容：文字最多 4 行、图片按比例放大到 248×156 以内并标尺寸、文件列出前 3 个；放在指针右下，不挡住落点。</li>
      <li>拖到其它程序上方时提示「＋ 复制到 …」：快照在指针旁显示小标签，卡片直接替换顶部的类型行。取消时预览滑回原位（约 200ms），放下后淡出。实际产品由目标程序决定能否接收，提示文字按目标窗口名生成。</li>
      <li>GPUI 实现约束：浮层可整体半透明，背景可用透明渐变；没有遮罩，底部渐隐在原生中按「背景渐变 + 文字逐行降低不透明度」近似，图片部分只能整体半透明。</li>
    </ul>
  </section>;
}
