import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type PointerEvent, type ReactNode } from "react";
import { NextIcon, NextTitlebar, nextStageStyle, type NextIconName } from "./GpuiAlignmentNextStage";
import "./GpuiAlignmentHistoryList.css";
import "./GpuiAlignmentHoverPreviewStage.css";

// 2026-10-24 proposal: item hover preview. Fixed samples only; no host data.
// Cold hover keeps the confirmed 0.5 s delay. Once a preview is showing, the
// popup glides to the next row and swaps its content without waiting again.
const COLD_DELAY = 500;
const LEAVE_GRACE = 180;
const WARM_GRACE = 400;
const AIM_HOLD = 140;
const FILE_HOVER = 120;
// Stage geometry: desktop padding + list window width + gap to the side popup.
const POPUP_LEFT = 28 + 360 + 10;
const FILES_HEAD = 36;
const FILE_ROW = 40;
const CASCADE_HEIGHT = 240;

type Timing = "warm" | "cold";
type Mode = "idle" | "waiting" | "showing" | "warm" | "aim";

function scene(sky: [string, string], hill: [string, string, string], sun: string, w = 640, h = 400): string {
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 640 400"><defs><linearGradient id="s" x2="0" y2="1"><stop stop-color="${sky[0]}"/><stop offset="1" stop-color="${sky[1]}"/></linearGradient></defs><path fill="url(#s)" d="M0 0h640v400H0z"/><circle fill="${sun}" cx="450" cy="125" r="43"/><path fill="${hill[0]}" d="M0 270 180 125 340 283 470 192 640 294v106H0z"/><path fill="${hill[1]}" d="M0 315 160 230 292 320 420 244 640 340v60H0z"/><path fill="${hill[2]}" d="m0 350 174-49 200 57 152-35 114 37v40H0z"/></svg>`)}`;
}
function screenshot(accent: string, w = 640, h = 400): string {
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 640 400"><path fill="#f4f5f7" d="M0 0h640v400H0z"/><path fill="#e3e6ea" d="M0 0h640v34H0z"/><circle cx="20" cy="17" r="6" fill="#ff6159"/><circle cx="40" cy="17" r="6" fill="#ffbd2e"/><circle cx="60" cy="17" r="6" fill="#28c941"/><path fill="#fff" d="M24 56h180v320H24z"/><path fill="${accent}" opacity=".85" d="M40 76h148v26H40z"/><path fill="#d5d9de" d="M40 118h120v12H40zm0 26h140v12H40zm0 26h96v12H40zm0 26h132v12H40z"/><path fill="#fff" d="M224 56h392v320H224z"/><path fill="${accent}" opacity=".25" d="M244 80h352v150H244z"/><path fill="${accent}" d="M268 200l60-60 50 40 70-80 90 100z" opacity=".7"/><path fill="#d5d9de" d="M244 250h300v14H244zm0 28h352v14H244zm0 28h220v14H244z"/></svg>`)}`;
}
const SUNSET = scene(["#aac8cd", "#eac9ad"], ["#7c9ca0", "#4d757e", "#34545e"], "#ffe7ba");
const NIGHT = scene(["#2b3a67", "#8e7cc3"], ["#4b4f7a", "#34375a", "#22243d"], "#f6f1d1");
const MEADOW = scene(["#bfe3f2", "#f2f6d8"], ["#8cbf7a", "#5f9b58", "#3f7443"], "#fff4b0");
const SHOT_A = screenshot("#4f7cff");
const SHOT_B = screenshot("#e0663f");
const GIF = "data:image/gif;base64,R0lGODlhIAAUAIEAANIeUAAAAAAAAAAAACH/C05FVFNDQVBFMi4wAwEAAAAh+QQACAAAACwAAAAAIAAUAAAIKwABCBxIsKDBgwgTKlzIsKHDhxAjSpxIsaLFixgzatzIsaPHjyBDihypMCAAIfkEARgAAQAsAAAAACAAFACBHtJQAAAAAAAAAAAACCsAAQgcSLCgwYMIEypcyLChw4cQI0qcSLGixYsYM2rcyLGjx48gQ4ocqTAgADs=";

type FileEntry = { name: string; meta: string; image?: string; gif?: boolean; folder: string };
type Segment = { text: string } | { image: string; label: string };
type Sample =
  | { id: string; kind: "text"; time: string; source: string; text: string; meta: string }
  | { id: string; kind: "image"; time: string; source: string; image: string; meta: string }
  | { id: string; kind: "rich"; time: string; source: string; title: string; segments: Segment[]; meta: string }
  | { id: string; kind: "files"; time: string; source: string; files: FileEntry[] };

const SAMPLES: Sample[] = [
  { id: "t1", kind: "text", time: "刚刚", source: "微信",
    text: "设计评审改到周五下午 3 点，会议链接 https://meeting.example.com/j/8812 ，记得带上超级菜单的截图和窗口菜单的对比稿。",
    meta: "62 字 · 1 行" },
  { id: "i1", kind: "image", time: "2 分钟前", source: "截图工具", image: SUNSET, meta: "图片 · 1280 × 800 · 248 KB" },
  { id: "q1", kind: "rich", time: "5 分钟前", source: "QQ", title: "QQ · 产品讨论群",
    segments: [
      { text: "@全体成员 新版窗口菜单的效果图，大家看看：" },
      { image: SHOT_A, label: "截图 1" },
      { text: "左边是现在的，右边是改完的。分组模式下同一个程序的窗口会折叠到一起。" },
      { image: SHOT_B, label: "截图 2" },
      { text: "有问题直接在群里回复～" }
    ],
    meta: "QQ 图文 · 2 张图片 · 74 字" },
  { id: "f1", kind: "files", time: "8 分钟前", source: "资源管理器", files: [
    { name: "窗口菜单-现状.png", meta: "1920 × 1080 · 412 KB", image: SHOT_A, folder: "D:\\设计\\超级菜单" },
    { name: "窗口菜单-提案.png", meta: "1920 × 1080 · 398 KB", image: SHOT_B, folder: "D:\\设计\\超级菜单" },
    { name: "夜景.jpg", meta: "4032 × 3024 · 3.1 MB", image: NIGHT, folder: "D:\\照片\\2026-10" },
    { name: "草地.jpg", meta: "4032 × 3024 · 2.8 MB", image: MEADOW, folder: "D:\\照片\\2026-10" },
    { name: "评审纪要.docx", meta: "Word 文档 · 36 KB", folder: "D:\\设计\\超级菜单" }
  ] },
  { id: "t2", kind: "text", time: "12 分钟前", source: "Visual Studio Code",
    text: "fn begin(&mut self, binding: Binding, now: Instant) -> Ticket {\n    // A warm owner skips the cold delay.\n    let delay = if self.warm(now) { Duration::ZERO } else { HOVER_DELAY };\n    let ticket = self.ticket();\n    self.active = Some(Active { binding, ticket, deadline: now + delay });\n    ticket\n}",
    meta: "代码 · 7 行 · 268 字" },
  { id: "g1", kind: "files", time: "20 分钟前", source: "资源管理器", files: [
    { name: "色彩循环.gif", meta: "32 × 20 · 动画 GIF", image: GIF, gif: true, folder: "D:\\示例" }
  ] },
  { id: "h1", kind: "rich", time: "26 分钟前", source: "Microsoft Edge", title: "网页 · GPUI 文档",
    segments: [
      { text: "GPUI 是一个混合即时模式与保留模式的 UI 框架，元素每帧重新构建，状态由实体持有。" },
      { image: MEADOW, label: "插图" },
      { text: "来源：https://www.gpui.rs/" }
    ],
    meta: "HTML · 1 张图片 · 58 字" },
  { id: "f2", kind: "files", time: "1 小时前", source: "资源管理器", files: [
    { name: "发布说明.md", meta: "Markdown · 4 KB", folder: "C:\\Projects\\eaclip" },
    { name: "cliphost-setup.exe", meta: "应用程序 · 18.6 MB", folder: "C:\\Projects\\eaclip\\.dev" }
  ] }
];

const LINK = /https?:\/\/[^\s，。）)]+/g;
function linkify(text: string): ReactNode[] {
  const parts: ReactNode[] = [];
  let last = 0;
  for (const match of text.matchAll(LINK)) {
    parts.push(text.slice(last, match.index));
    parts.push(<span key={match.index} className="hp-link">{match[0]}</span>);
    last = (match.index ?? 0) + match[0].length;
  }
  parts.push(text.slice(last));
  return parts;
}

function fileIcon(file: FileEntry): NextIconName { return file.image ? "image" : "file"; }
function sampleKind(sample: Sample): string {
  if (sample.kind === "files") return sample.files.length === 1 ? (sample.files[0].image ? "single-media" : "single-file") : "files";
  return sample.kind;
}
/** Popup width per content: text tooltip, media, rich card, file flyout. */
function popupWidth(sample: Sample): number {
  const kind = sampleKind(sample);
  return kind === "image" || kind === "single-media" ? 400 : kind === "rich" ? 380 : kind === "files" ? 288 : 340;
}

/** Isolated design stage for list hover timing and per-type preview content. */
export function GpuiAlignmentHoverPreviewStage(): JSX.Element {
  const [timing, setTiming] = useState<Timing>("warm");
  const [active, setActive] = useState<{ id: string; top: number } | null>(null);
  const [mode, setMode] = useState<Mode>("idle");
  const [hoverRow, setHoverRow] = useState<string | null>(null);
  const [file, setFile] = useState<number | null>(null);
  const [fileOpen, setFileOpen] = useState<number | null>(null);
  const [notice, setNotice] = useState("悬停条目 0.5 秒后显示；显示后在条目间移动会直接切换。");
  const [height, setHeight] = useState(0);
  const desktopRef = useRef<HTMLDivElement>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const showTimer = useRef<number>();
  const hideTimer = useRef<number>();
  const fileTimer = useRef<number>();
  const warmUntil = useRef(0);
  const visible = useRef(false);
  const pointer = useRef<{ x: number; y: number; dx: number; dy: number } | null>(null);
  const sample = SAMPLES.find((entry) => entry.id === active?.id);

  useEffect(() => () => { clearTimeout(showTimer.current); clearTimeout(hideTimer.current); clearTimeout(fileTimer.current); }, []);
  useLayoutEffect(() => {
    const node = contentRef.current;
    if (!node) return;
    const observer = new ResizeObserver(() => setHeight(node.offsetHeight));
    observer.observe(node);
    setHeight(node.offsetHeight);
    return () => observer.disconnect();
  }, [active?.id]);

  function rowTop(id: string): number {
    const desk = desktopRef.current;
    const row = desk?.querySelector<HTMLElement>(`[data-hp-row="${id}"]`);
    if (!desk || !row) return 0;
    return row.getBoundingClientRect().top - desk.getBoundingClientRect().top;
  }
  function show(id: string, focusFile: number | null): void {
    clearTimeout(showTimer.current);
    clearTimeout(hideTimer.current);
    visible.current = true;
    setActive({ id, top: rowTop(id) });
    setMode("showing");
    setFileOpen(focusFile);
    setFile(focusFile);
  }
  function hide(): void {
    clearTimeout(showTimer.current);
    clearTimeout(fileTimer.current);
    if (visible.current) warmUntil.current = performance.now() + WARM_GRACE;
    visible.current = false;
    setActive(null);
    setFile(null);
    setFileOpen(null);
    setMode(performance.now() < warmUntil.current && timing === "warm" ? "warm" : "idle");
    if (timing === "warm") window.setTimeout(() => setMode((old) => old === "warm" && !visible.current ? "idle" : old), WARM_GRACE + 20);
  }
  /** Heading right into the open popup keeps it briefly, like a cascade submenu. */
  function aiming(): boolean {
    const p = pointer.current;
    const rect = desktopRef.current?.querySelector(".hp-popup")?.getBoundingClientRect();
    if (!p || !rect || p.dx <= 0 || p.x >= rect.left) return false;
    const y = p.y + (p.dy / p.dx) * (rect.left - p.x);
    return y >= rect.top - 16 && y <= rect.bottom + 16;
  }
  function enterRow(id: string, focusFile: number | null = null): void {
    setHoverRow(id);
    clearTimeout(hideTimer.current);
    clearTimeout(showTimer.current);
    if (active?.id === id && visible.current) {
      if (focusFile !== null) { setFileOpen(focusFile); setFile(focusFile); }
      return;
    }
    const warm = timing === "warm" && (visible.current || performance.now() < warmUntil.current);
    if (warm && visible.current && aiming()) {
      setMode("aim");
      showTimer.current = window.setTimeout(() => show(id, focusFile), AIM_HOLD);
      return;
    }
    if (warm) { show(id, focusFile); return; }
    if (visible.current) { visible.current = false; setActive(null); }
    setMode("waiting");
    showTimer.current = window.setTimeout(() => show(id, focusFile), COLD_DELAY);
  }
  function leaveRow(): void {
    setHoverRow(null);
    clearTimeout(showTimer.current);
    if (!visible.current) { setMode("idle"); return; }
    clearTimeout(hideTimer.current);
    hideTimer.current = window.setTimeout(hide, LEAVE_GRACE);
  }
  function trackPointer(event: PointerEvent): void {
    const prev = pointer.current;
    pointer.current = { x: event.clientX, y: event.clientY, dx: prev ? event.clientX - prev.x : 0, dy: prev ? event.clientY - prev.y : 0 };
  }
  function enterFile(index: number): void {
    clearTimeout(fileTimer.current);
    setFile(index);
    fileTimer.current = window.setTimeout(() => setFileOpen(index), fileOpen === null ? FILE_HOVER : 0);
  }

  const statusText = mode === "waiting" ? `首次悬停：等待 ${COLD_DELAY / 1000} 秒`
    : mode === "aim" ? "正朝弹层移动：暂保持当前预览"
    : mode === "showing" ? (timing === "warm" ? "已预热：切换条目直接过渡" : "当前方案：每次切换都重新等待")
    : mode === "warm" ? `离开 ${WARM_GRACE} ms 内回到列表仍直接显示` : "空闲";

  const width = sample ? popupWidth(sample) : 340;
  const desktopHeight = desktopRef.current?.clientHeight ?? 640;
  const top = active ? Math.max(12, Math.min(active.top, desktopHeight - (height || 120) - 12)) : 0;
  const filesSample = sample?.kind === "files" && sample.files.length > 1 ? sample : null;
  const cascade = filesSample && fileOpen !== null ? filesSample.files[fileOpen] : null;

  return <section className="hp-design" aria-label="条目悬浮预览设计舞台">
    <div className="hp-toolbar">
      <div className="hp-segmented" role="radiogroup" aria-label="切换方式">
        <button type="button" role="radio" aria-checked={timing === "warm"} className={timing === "warm" ? "is-active" : ""}
          onClick={() => { setTiming("warm"); hide(); }}>预热切换（提案）</button>
        <button type="button" role="radio" aria-checked={timing === "cold"} className={timing === "cold" ? "is-active" : ""}
          onClick={() => { setTiming("cold"); warmUntil.current = 0; hide(); }}>每次等待（当前）</button>
      </div>
      <span className={`hp-status is-${mode}`} aria-live="polite"><i />{statusText}</span>
    </div>
    <div className="hp-desktop" ref={desktopRef} onPointerMove={trackPointer}>
      <section className="hp-window next-stage" style={nextStageStyle() as CSSProperties} aria-label="剪贴板列表">
        <NextTitlebar view="clipboard" onView={() => {}} paused={false} onPausedChange={() => {}}
          search={{ view: "clipboard", query: "", onQuery: () => {} }} />
        <ul className="gpui-align-list gpui-standard-list hp-list" role="listbox" aria-label="悬浮预览样例"
          onScroll={() => { warmUntil.current = 0; hide(); }}>
          {SAMPLES.map((entry, index) => <li key={entry.id} role="option" aria-selected={active?.id === entry.id}
            data-hp-row={entry.id}
            className={`gpui-standard-row${active?.id === entry.id || hoverRow === entry.id ? " is-previewed" : ""}`}
            onPointerEnter={() => enterRow(entry.id)} onPointerLeave={leaveRow}
            onClick={() => setNotice("预览：单击条目沿原规则粘贴")}>
            <div className="gpui-standard-header">
              <div className="gpui-standard-metadata">
                <span className="gpui-standard-index">{index + 1}</span>
                <time>{entry.time}</time><span className="hp-source">{entry.source}</span>
              </div>
            </div>
            <RowBody sample={entry} onFile={(fileIndex) => enterRow(entry.id, fileIndex)} />
          </li>)}
        </ul>
        <footer className="hp-window-foot"><span>{SAMPLES.length} 条</span><NextIcon name="gear" /></footer>
      </section>

      {sample && <aside className={`hp-popup is-${sampleKind(sample)}${timing === "warm" ? " is-glide" : ""}`} aria-label="悬浮预览"
        style={{ top, left: POPUP_LEFT, width, height: height || undefined }}
        onPointerEnter={() => { clearTimeout(hideTimer.current); clearTimeout(showTimer.current); setMode("showing"); }}
        onPointerLeave={() => { clearTimeout(hideTimer.current); hideTimer.current = window.setTimeout(hide, LEAVE_GRACE); }}>
        <div ref={contentRef} key={sample.id} className="hp-content">
          <PopupBody sample={sample} file={file} onFile={enterFile}
            onOpen={(name) => setNotice(`预览：打开「${name}」`)}
            onMenu={(name) => setNotice(`预览：「${name}」右键弹出与文件菜单相同的操作`)} />
        </div>
      </aside>}
      {sample && cascade && <aside className="hp-cascade" aria-label="文件预览"
        style={{ top: Math.max(12, Math.min(top + 4 + FILES_HEAD + (fileOpen ?? 0) * FILE_ROW - 8, desktopHeight - CASCADE_HEIGHT - 12)), left: POPUP_LEFT + width + 6 }}
        onPointerEnter={() => clearTimeout(hideTimer.current)}
        onPointerLeave={() => { clearTimeout(hideTimer.current); hideTimer.current = window.setTimeout(hide, LEAVE_GRACE); }}>
        <div key={cascade.name} className="hp-content">
          {cascade.image ? <img className={cascade.gif ? "is-gif" : ""} src={cascade.image} alt={cascade.name} />
            : <div className="hp-file-info"><NextIcon name="file" size={28} /><span>此类型不提供画面预览</span></div>}
          <footer><strong>{cascade.name}</strong><span>{cascade.meta}</span></footer>
        </div>
      </aside>}
    </div>
    <p className="hp-notice" aria-live="polite">{notice}</p>
    <ul className="hp-rules">
      <li><b>首次</b>：仍需悬停 0.5 秒。<b>显示后</b>移到其它条目，弹层直接滑到新位置并淡入新内容，不再重新等待；离开列表超过 0.4 秒后恢复首次等待。滚动或打开菜单会立即收起并恢复首次等待。</li>
      <li><b>整条预览</b>：单张图片和单个图片／GIF／视频文件，悬停整条（不只是缩略图）就显示大图。QQ 和网页等图文混排，用一张较大的卡片按原顺序显示文字和图片，不再单独预览某张图。</li>
      <li><b>多个文件</b>：右侧显示文件列表，类似超级菜单。悬停列表中的文件，旁边级联出它的预览；单击打开，右键显示与文件菜单相同的操作。悬停条目里的某个文件，会直接定位到它。</li>
      <li>朝多文件列表斜向移动时，经过的其它条目会先保持当前弹层 {AIM_HOLD} ms，不会中途切走（与超级菜单子菜单一样）。预览仍只出现在主窗口左右两侧，不抢焦点。</li>
    </ul>
  </section>;
}

function RowBody({ sample, onFile }: { sample: Sample; onFile: (index: number) => void }): JSX.Element {
  if (sample.kind === "text") return <div className="gpui-standard-text">{sample.text}</div>;
  if (sample.kind === "image") return <img className="gpui-standard-thumbnail hp-row-thumb" src={sample.image} alt="图片" draggable={false} />;
  if (sample.kind === "rich") {
    const text = sample.segments.flatMap((segment) => "text" in segment ? [segment.text] : []).join(" ");
    const images = sample.segments.flatMap((segment) => "image" in segment ? [segment.image] : []);
    return <div className="hp-row-rich"><div className="gpui-standard-text">{text}</div>
      <div className="hp-row-strip">{images.map((image, index) => <img key={index} src={image} alt="" />)}</div></div>;
  }
  if (sample.files.length === 1 && sample.files[0].image) {
    const only = sample.files[0];
    return <div className="hp-row-file"><img className={only.gif ? "is-gif" : ""} src={only.image} alt="" /><span>{only.name}</span></div>;
  }
  return <div className="gpui-standard-files">{sample.files.map((entry, index) =>
    <span key={entry.name} className="gpui-standard-file" title={`${entry.folder}\\${entry.name}`}
      onPointerEnter={(event) => { event.stopPropagation(); onFile(index); }}>
      <NextIcon name={fileIcon(entry)} /><span>{entry.name}</span>
    </span>)}</div>;
}

function PopupBody({ sample, file, onFile, onOpen, onMenu }: {
  sample: Sample; file: number | null; onFile: (index: number) => void; onOpen: (name: string) => void; onMenu: (name: string) => void;
}): JSX.Element {
  if (sample.kind === "text") return <div className="hp-text-card">
    <div className="hp-text">{linkify(sample.text)}</div>
    <footer>{sample.meta} · {sample.source} · {sample.time}</footer>
  </div>;
  if (sample.kind === "image") return <div className="hp-media-card">
    <img src={sample.image} alt="图片预览" />
    <footer><strong>{sample.meta}</strong><span>{sample.source} · {sample.time}</span></footer>
  </div>;
  if (sample.kind === "rich") return <div className="hp-rich-card">
    <header><NextIcon name={sample.source === "QQ" ? "clipboard" : "link"} /><strong>{sample.title}</strong><time>{sample.time}</time></header>
    <div className="hp-rich-body">{sample.segments.map((segment, index) => "text" in segment
      ? <p key={index}>{linkify(segment.text)}</p>
      : <img key={index} src={segment.image} alt={segment.label} />)}</div>
    <footer>{sample.meta}</footer>
  </div>;
  if (sample.files.length === 1) {
    const only = sample.files[0];
    return <div className="hp-media-card">
      {only.image ? <img className={only.gif ? "is-gif" : ""} src={only.image} alt={only.name} />
        : <div className="hp-file-info"><NextIcon name="file" size={28} /><span>{only.folder}\{only.name}</span></div>}
      <footer><strong>{only.name}</strong><span>{only.meta} · {only.gif ? "动图自动播放" : only.folder}</span></footer>
    </div>;
  }
  const images = sample.files.filter((entry) => entry.image).length;
  return <div className="hp-files" role="menu" aria-label="文件列表">
    <header><strong>{sample.files.length} 个文件</strong><span>{images ? `${images} 张图片 · ` : ""}{sample.time}</span></header>
    {sample.files.map((entry, index) => <button key={entry.name} type="button" role="menuitem"
      className={`hp-file-row${file === index ? " is-active" : ""}`}
      onPointerEnter={() => onFile(index)} onClick={() => onOpen(entry.name)}
      onContextMenu={(event) => { event.preventDefault(); onMenu(entry.name); }}>
      {entry.image ? <img className={entry.gif ? "is-gif" : ""} src={entry.image} alt="" /> : <span className="hp-file-icon"><NextIcon name="file" /></span>}
      <span className="hp-file-text"><b>{entry.name}</b><small>{entry.meta}</small></span>
    </button>)}
    <footer>单击打开 · 右键更多操作</footer>
  </div>;
}
