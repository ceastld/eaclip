import { useEffect, useRef, useState, type KeyboardEvent, type MutableRefObject } from "react";
import { NextIcon, type NextIconName } from "./GpuiAlignmentNextStage";
import "./GpuiAlignmentClipboardHubStage.css";

// Redesign proposal for the super menu clipboard category (2026-10-23). Fixed
// samples only: no clipboard, paste target or pin provider is touched. Rows use
// the same fields as `ClipboardItemDto` (kind, source process, create time,
// text length, image size, file paths, isTop) so GPUI can draw the same thing.
export type ClipHubLayout = "panel" | "menu";
export type ClipHubState = "ready" | "loading" | "empty";

type ClipKind = "text" | "html" | "link" | "image" | "file";
type ClipSample = {
  id: string;
  kind: ClipKind;
  title: string;
  body: string;
  source: string;
  time: string;
  size: string;
  isTop?: boolean;
  url?: string;
  files?: string[];
  image?: { src: string; width: number; height: number };
};

const KIND_LABEL: Record<ClipKind, string> = { text: "文本", html: "富文本", link: "链接", image: "图片", file: "文件" };
const KIND_ICON: Record<ClipKind, NextIconName> = { text: "text", html: "code", link: "link", image: "image", file: "file" };

function svgImage(svg: string): string { return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`; }
const SCREENSHOT = svgImage(`<svg xmlns="http://www.w3.org/2000/svg" width="1280" height="720" viewBox="0 0 1280 720">
<rect width="1280" height="720" fill="#1f2430"/><rect width="1280" height="44" fill="#2b3140"/>
<circle cx="28" cy="22" r="7" fill="#ff6159"/><circle cx="52" cy="22" r="7" fill="#ffbd2e"/><circle cx="76" cy="22" r="7" fill="#28c941"/>
<rect x="0" y="44" width="240" height="676" fill="#252a36"/>${[0, 1, 2, 3, 4, 5, 6].map((i) => `<rect x="24" y="${80 + i * 44}" width="${150 - (i % 3) * 24}" height="14" rx="7" fill="#3a4152"/>`).join("")}
<rect x="280" y="84" width="520" height="22" rx="6" fill="#66a4ff"/>${[0, 1, 2, 3, 4, 5, 6, 7].map((i) => `<rect x="280" y="${140 + i * 34}" width="${880 - (i % 4) * 120}" height="12" rx="6" fill="#3a4152"/>`).join("")}
<rect x="280" y="440" width="420" height="220" rx="12" fill="#2f3646"/><rect x="730" y="440" width="420" height="220" rx="12" fill="#2f3646"/>
<rect x="306" y="468" width="160" height="14" rx="7" fill="#7dd3a8"/><rect x="756" y="468" width="200" height="14" rx="7" fill="#f2b56b"/></svg>`);
const PHOTO = svgImage(`<svg xmlns="http://www.w3.org/2000/svg" width="960" height="640" viewBox="0 0 960 640">
<defs><linearGradient id="s" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fbc78d"/><stop offset=".55" stop-color="#f08a6c"/><stop offset="1" stop-color="#6b4b8a"/></linearGradient></defs>
<rect width="960" height="640" fill="url(#s)"/><circle cx="640" cy="300" r="70" fill="#ffe7b8"/>
<path d="M0 470 L180 330 L320 430 L470 290 L640 450 L790 340 L960 460 L960 640 L0 640Z" fill="#3e2f5b"/>
<path d="M0 540 L220 430 L400 520 L600 420 L800 520 L960 470 L960 640 L0 640Z" fill="#241c3a"/></svg>`);

export const CLIP_HUB_SAMPLES: ClipSample[] = [
  { id: "c1", kind: "text", title: "会议纪要：周四前完成超级菜单剪贴板分类的重新设计，先出预览再同步 GPUI。", body: "会议纪要：周四前完成超级菜单剪贴板分类的重新设计，先出预览再同步 GPUI。\n\n1. 列表显示类型、来源和时间\n2. 右侧预览按类型排版\n3. 粘贴作为主操作，删除单独放置", source: "Feishu", time: "刚刚", size: "62 字" },
  { id: "c2", kind: "link", title: "Releases · ceastld/eaclip", body: "https://github.com/ceastld/eaclip/releases", url: "https://github.com/ceastld/eaclip/releases", source: "chrome", time: "2 分钟前", size: "github.com" },
  { id: "c3", kind: "image", title: "截图 1280 × 720", body: "", image: { src: SCREENSHOT, width: 1280, height: 720 }, source: "Snipaste", time: "5 分钟前", size: "214 KB" },
  { id: "c4", kind: "text", title: "pwsh ./dev-cliphost-gpui.ps1 restart", body: "pwsh ./dev-cliphost-gpui.ps1 restart", source: "WindowsTerminal", time: "12 分钟前", size: "36 字" },
  { id: "c5", kind: "file", title: "native-ui-refactor.md 等 3 个文件", body: "", files: ["C:\\example\\clip\\host\\docs\\native-ui-refactor.md", "C:\\example\\clip\\host\\docs\\relay-wire-v1.md", "C:\\example\\clip\\ui-design\\README.md"], source: "explorer", time: "25 分钟前", size: "3 个文件" },
  { id: "c6", kind: "text", title: "收到，我稍后确认后回复你。", body: "收到，我稍后确认后回复你。", source: "WeChat", time: "昨天", size: "13 字", isTop: true },
  { id: "c7", kind: "html", title: "发布范围：剪贴板 n10 与超级菜单 n10 的正文、内嵌版本和更新说明", body: "发布范围：剪贴板 n10 与超级菜单 n10 的正文、内嵌版本和更新说明。\n\n主页按使用与下载变化维护；用户明确缩小范围时遵从该范围。", source: "WINWORD", time: "1 小时前", size: "58 字" },
  { id: "c8", kind: "text", title: "{ \"port\": 28965, \"host\": \"127.0.0.1\", \"session\": \"menu\" }", body: "{\n  \"port\": 28965,\n  \"host\": \"127.0.0.1\",\n  \"session\": \"menu\"\n}", source: "Code", time: "1 小时前", size: "61 字" },
  { id: "c9", kind: "image", title: "图片 960 × 640", body: "", image: { src: PHOTO, width: 960, height: 640 }, source: "PixPin", time: "2 小时前", size: "88 KB" },
  { id: "c10", kind: "text", title: "The category bar stays centered at the top of the screen; content scrolls on its own.", body: "The category bar stays centered at the top of the screen; content scrolls on its own. Wheel on the bar cycles categories, wheel inside a submenu loads the next page.", source: "Code", time: "3 小时前", size: "164 字" },
  { id: "c11", kind: "file", title: "clip", body: "", files: ["C:\\example\\clip"], source: "explorer", time: "昨天", size: "文件夹" },
  { id: "c12", kind: "text", title: "28965", body: "28965", source: "Code", time: "昨天", size: "5 字" }
];

type Action = { id: "paste" | "copy" | "simulate" | "pin" | "open" | "delete"; label: string; icon: NextIconName };
function actionsFor(item: ClipSample): Action[] {
  const list: Action[] = [{ id: "copy", label: "复制", icon: "copy" }];
  if (item.kind !== "image" && item.kind !== "file") list.push({ id: "simulate", label: "模拟输入", icon: "keyboard" });
  if (item.kind === "image") list.push({ id: "pin", label: "贴图", icon: "pin" });
  if (item.kind === "link" || item.kind === "file") list.push({ id: "open", label: "打开", icon: "open-panel" });
  return list;
}
function fileName(path: string): string { return path.split("\\").pop() || path; }
const isFolder = (path: string): boolean => !fileName(path).includes(".");

// Same titles as the file category's context menu (`menu_api::file_context_with_types`).
const FILE_CONTEXT: (string | null)[] = ["定位文件", "复制文件", "复制并粘贴", "剪切文件", null, "复制完整路径", "复制更多", null, "添加到文件菜单"];
const FOLDER_CHILDREN: Record<string, string[]> = {
  clip: ["frontend", "host", "ui-design", "AGENTS.md", "DESIGN.md", "README.md"]
};
type FileMenu = { path: string; mode: "context" | "children"; top: number };

/** Same per-kind title/meta rule as GPUI `clip_row_view`: never an image file name. */
function rowView(item: ClipSample): { title: string; meta: string[]; twoLines: boolean } {
  if (item.kind === "image") return { title: `图片 · ${item.image!.width} × ${item.image!.height}`, meta: [item.source, item.time, item.size], twoLines: false };
  if (item.kind === "file" && item.files) {
    const names = item.files.slice(0, 2).map(fileName);
    const more = item.files.length > names.length ? ` 等 ${item.files.length} 个` : "";
    const folder = item.files[0].replace(/[\\/][^\\/]*$/, "");
    return { title: names.join("、") + more, meta: [item.time, folder], twoLines: false };
  }
  const host = item.url ? new URL(item.url).hostname.replace(/^www\./, "") : "";
  return { title: item.body.split(/\s+/).join(" ").trim() || item.title, meta: [host, item.source, item.time].filter(Boolean), twoLines: item.kind !== "link" };
}

function KindTile({ item }: { item: ClipSample }): JSX.Element {
  if (item.image) return <span className="ch-tile ch-tile-image" aria-hidden><img src={item.image.src} alt="" /></span>;
  const icon = item.kind === "file" && item.files?.length === 1 && !fileName(item.files[0]).includes(".") ? "folder-closed" : KIND_ICON[item.kind];
  return <span className={`ch-tile ch-tile-${item.kind}`} aria-hidden><NextIcon name={icon} size={14} /></span>;
}

function Preview({ item, compact }: { item: ClipSample; compact?: boolean }): JSX.Element {
  if (item.image) return <div className="ch-image-frame"><img src={item.image.src} alt={item.title} /><span>{item.image.width} × {item.image.height} · {item.size}</span></div>;
  if (item.files) return <ul className="ch-files">{item.files.map((path) => <li key={path} title={path}>
    <NextIcon name={fileName(path).includes(".") ? "file" : "folder-closed"} size={14} /><span><b>{fileName(path)}</b><small>{path}</small></span></li>)}</ul>;
  if (item.kind === "link") return <div className="ch-link"><b>{item.title}</b><span>{item.url}</span></div>;
  const mono = item.body.startsWith("{") || item.body.startsWith("pwsh ");
  return <div className={`ch-text${mono ? " is-mono" : ""}${compact ? " is-compact" : ""}`}>{item.body}</div>;
}

export function GpuiAlignmentClipboardHubStage({ layout, state, onNotice, onDismiss, keyHandler, stageSize }: {
  layout: ClipHubLayout;
  state: ClipHubState;
  onNotice: (message: string) => void;
  onDismiss: () => void;
  keyHandler: MutableRefObject<((event: KeyboardEvent<HTMLElement>) => boolean) | null>;
  stageSize: { width: number; height: number };
}): JSX.Element {
  const [items, setItems] = useState(() => CLIP_HUB_SAMPLES.map((item) => ({ ...item })));
  const [selected, setSelected] = useState(0);
  const [fileMenu, setFileMenu] = useState<FileMenu | null>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const rowRefs = useRef(new Map<number, HTMLButtonElement>());
  const visible = state === "ready" ? items : [];
  const current = visible[Math.min(selected, visible.length - 1)];

  useEffect(() => { rowRefs.current.get(selected)?.scrollIntoView({ block: "nearest" }); setFileMenu(null); }, [selected]);
  useEffect(() => {
    keyHandler.current = (event) => {
      if (!visible.length || event.shiftKey) return false;
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        setSelected((old) => (old + (event.key === "ArrowDown" ? 1 : -1) + visible.length) % visible.length);
        return true;
      }
      if (event.key === "Enter" && !event.repeat) { run("paste"); return true; }
      return false;
    };
    return () => { keyHandler.current = null; };
  });

  function run(action: Action["id"]): void {
    if (!current) return;
    const name = current.title.length > 24 ? `${current.title.slice(0, 24)}…` : current.title;
    setFileMenu(null);
    if (action === "delete") {
      setItems((old) => old.filter((item) => item.id !== current.id));
      setSelected((old) => Math.max(0, Math.min(old, visible.length - 2)));
      onNotice(`预览：已删除「${name}」`);
      return;
    }
    const message = { paste: "粘贴到原窗口并关闭", copy: "已复制", simulate: "模拟输入到原窗口并关闭", pin: "贴图", open: "打开并关闭" }[action];
    onNotice(`预览：${message} · ${name}`);
    if (action === "paste" || action === "simulate" || action === "open") onDismiss();
  }

  const rows = visible.map((item, index) => <button type="button" role="option" key={item.id} aria-selected={index === selected}
    className={`ch-row${index === selected ? " is-selected" : ""}${item.image ? " has-thumb" : ""}`} data-clip-option={item.id} title={item.title}
    ref={(element) => { if (element) rowRefs.current.set(index, element); else rowRefs.current.delete(index); }}
    onPointerEnter={() => setSelected(index)} onMouseDown={(event) => event.preventDefault()} onClick={() => { setSelected(index); run("paste"); }}>
    {layout === "panel" && item.image ? <span className="ch-thumb" aria-hidden><img src={item.image.src} alt="" /></span> : <KindTile item={item} />}
    {layout === "panel" ? (() => { const view = rowView(item); return <span className="ch-row-main">
      <span className={`ch-row-title${view.twoLines ? " is-two-lines" : ""}`}>{view.title}</span>
      <span className="ch-row-meta">{view.meta.map((part, index) => <span key={index}>{index > 0 && <i>·</i>}{part}</span>)}</span></span>; })()
      : <span className="ch-row-title">{item.title}</span>}
    {item.isTop && <span className="ch-row-pin" title="已置顶"><NextIcon name="pin-top" size={12} /></span>}
    {layout === "menu" && <span className="ch-row-time">{item.time}</span>}
  </button>);

  const placeholder = state === "loading" ? <div className="ch-placeholder"><span className="ch-spinner" aria-hidden />正在读取剪贴板历史…</div>
    : <div className="ch-placeholder"><NextIcon name="clipboard" size={28} /><b>暂无剪贴板条目</b><span>复制文字、图片或文件后会出现在这里</span></div>;

  const meta = current && <div className="ch-meta"><span className="ch-kind-chip"><NextIcon name={KIND_ICON[current.kind]} size={12} />{KIND_LABEL[current.kind]}</span>
    <span>{current.source}</span><i>·</i><span>{current.time}</span><i>·</i><span>{current.size}</span></div>;

  if (layout === "menu") {
    const listWidth = Math.min(320, stageSize.width - 24);
    const flyWidth = Math.min(340, stageSize.width - listWidth - 30);
    const canFly = flyWidth >= 240;
    const flyHeight = 330;
    const flyTop = Math.max(124, Math.min(161 + selected * 28 - 40, stageSize.height - flyHeight - 46));
    return <>
      <div className="wt-purpose">悬停预览 · 单击或 Enter 粘贴</div>
      <div className="wt-menu ch-menu-list" role="listbox" aria-label="剪贴板历史" style={{ width: listWidth }}>
        <div className="wt-menu-heading">最近复制<span>{state === "ready" ? `${visible.length} 条` : ""}</span></div>
        {visible.length ? rows : placeholder}
      </div>
      {current && canFly && <div className="wt-menu ch-flyout" role="group" aria-label="条目预览" style={{ left: listWidth + 18, top: flyTop, width: flyWidth, height: flyHeight }}
        onPointerDown={(event) => event.stopPropagation()}>
        {meta}
        <div className="ch-flyout-body"><Preview item={current} compact /></div>
        <div className="wt-separator" />
        <button type="button" className="wt-row ch-menu-primary" onMouseDown={(event) => event.preventDefault()} onClick={() => run("paste")}><NextIcon name="paste" size={14} /><span>粘贴</span><span className="wt-spacer" /><kbd>Enter</kbd></button>
        {actionsFor(current).map((action) => <button type="button" key={action.id} className="wt-row" onMouseDown={(event) => event.preventDefault()} onClick={() => run(action.id)}><NextIcon name={action.icon} size={14} /><span>{action.label}</span></button>)}
        <div className="wt-separator" />
        <button type="button" className="wt-row wt-danger" onMouseDown={(event) => event.preventDefault()} onClick={() => run("delete")}><NextIcon name="delete" size={14} /><span>删除</span></button>
      </div>}
    </>;
  }

  function openFileMenu(path: string, mode: FileMenu["mode"], row: HTMLElement): void {
    const stage = panelRef.current?.parentElement?.getBoundingClientRect();
    const top = stage ? row.getBoundingClientRect().top - stage.top - 5 : 160;
    setFileMenu((old) => old?.path === path && old.mode === mode ? null : { path, mode, top });
  }
  const panelWidth = Math.min(780, stageSize.width - 24);
  const cascadeWidth = 240;
  // The panel shares the strip's left edge (12), like GPUI `clipboard_hub_rect`.
  const cascadeLeft = Math.min(12 + panelWidth + 6, stageSize.width - cascadeWidth - 12);
  const fileRows = current?.files && <div className="ch-file-rows" role="menu" aria-label="文件">
    {current.files.map((path) => <div key={path} role="menuitem" tabIndex={-1} title={path}
      className={`ch-file-row${fileMenu?.path === path ? " is-open" : ""}`}
      onMouseDown={(event) => event.preventDefault()}
      onClick={() => { onNotice(`预览：打开「${fileName(path)}」并关闭`); onDismiss(); }}
      onContextMenu={(event) => { event.preventDefault(); openFileMenu(path, "context", event.currentTarget); }}>
      <NextIcon name={isFolder(path) ? "folder-closed" : "file"} size={14} />
      <span className="ch-file-name"><b>{fileName(path)}</b><small>{path}</small></span>
      {isFolder(path) && <button type="button" className="ch-expand" aria-label={`展开 ${fileName(path)}`}
        onClick={(event) => { event.stopPropagation(); openFileMenu(path, "children", event.currentTarget.parentElement!); }}>
        <NextIcon name="chevron-right" size={13} /></button>}
    </div>)}
    <p className="ch-file-hint">单击打开 · 右键更多文件操作 · 箭头展开文件夹</p>
  </div>;
  const cascade = fileMenu && <div className="wt-menu ch-cascade" role="menu" aria-label={fileMenu.mode === "context" ? "文件操作" : "文件夹内容"}
    style={{ left: cascadeLeft, top: Math.max(116, Math.min(fileMenu.top, stageSize.height - 330)), width: cascadeWidth }}
    onPointerDown={(event) => event.stopPropagation()} onContextMenu={(event) => event.preventDefault()}>
    {fileMenu.mode === "context"
      ? FILE_CONTEXT.map((title, index) => title === null ? <div key={index} className="wt-separator" />
        : <button type="button" role="menuitem" key={title} className="wt-row" onMouseDown={(event) => event.preventDefault()}
          onClick={() => { onNotice(`预览：${title} · ${fileName(fileMenu.path)}`); if (title !== "复制更多") setFileMenu(null); }}>
          <span>{title}</span>{title === "复制更多" && <><span className="wt-spacer" /><NextIcon name="chevron-right" size={12} /></>}</button>)
      : (FOLDER_CHILDREN[fileName(fileMenu.path)] ?? ["（空文件夹）"]).map((name) => <button type="button" role="menuitem" key={name} className="wt-row"
        onMouseDown={(event) => event.preventDefault()} onClick={() => { onNotice(`预览：打开「${name}」并关闭`); onDismiss(); }}>
        <NextIcon name={name.includes(".") ? "file" : "folder-closed"} size={14} /><span>{name}</span>
        {!name.includes(".") && <><span className="wt-spacer" /><NextIcon name="chevron-right" size={12} /></>}</button>)}
  </div>;

  return <><div className="ch-panel" ref={panelRef} role="group" aria-label="剪贴板历史" onPointerDown={(event) => { event.stopPropagation(); if (!(event.target as HTMLElement).closest(".ch-file-row")) setFileMenu(null); }}>
    <div className="ch-list">
      <div className="ch-list-head"><span>最近复制</span><span>{state === "ready" ? `${visible.length} 条` : ""}</span></div>
      <div className="ch-list-rows" role="listbox" aria-label="剪贴板条目">{visible.length ? rows : placeholder}</div>
      <div className="ch-hints"><kbd>↑</kbd><kbd>↓</kbd>选择<kbd>Enter</kbd>粘贴<kbd>Esc</kbd>关闭</div>
    </div>
    <div className="ch-detail">
      {current ? <>
        <div className="ch-detail-head">{meta}{current.isTop && <span className="ch-top-badge"><NextIcon name="pin-top" size={12} />置顶</span>}</div>
        <div className={`ch-detail-body${current.files ? " is-files" : ""}`}>{fileRows || <Preview item={current} />}</div>
        <div className="ch-actions">
          <button type="button" className="ch-primary" onMouseDown={(event) => event.preventDefault()} onClick={() => run("paste")}><NextIcon name="paste" size={14} />粘贴<kbd>Enter</kbd></button>
          {actionsFor(current).map((action) => <button type="button" key={action.id} className="ch-ghost" onMouseDown={(event) => event.preventDefault()} onClick={() => run(action.id)}><NextIcon name={action.icon} size={14} />{action.label}</button>)}
          <span className="wt-spacer" />
          <button type="button" className="ch-ghost ch-delete" aria-label="删除" title="删除" onMouseDown={(event) => event.preventDefault()} onClick={() => run("delete")}><NextIcon name="delete" size={14} /></button>
        </div>
      </> : <div className="ch-detail-empty">{state === "loading" ? "" : "没有可预览的条目"}</div>}
    </div>
  </div>{cascade}</>;
}
