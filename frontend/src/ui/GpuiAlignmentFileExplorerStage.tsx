import { useEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent } from "react";
import tokens from "../../../ui-design/clip-main.tokens.json";
import browserFixture from "../../../ui-design/file-browser.fixture.json";
import { NextIcon, type NextIconName } from "./GpuiAlignmentNextStage";
import "./GpuiAlignmentFileExplorerStage.css";

type PreviewState = "ready" | "loading" | "empty" | "error";
export type Entry = { name: string; folder?: boolean; bytes?: number; modified: string; kind: string; size?: string; icon?: NextIconName };
export type Place = { name: string; path: string; icon: NextIconName; detail: string };
export type Drive = { name: string; path: string; kind: string; free?: string; total?: string; used?: number; system?: boolean; cloud?: boolean };
type Props = {
  initialLocation?: string;
  previewState?: PreviewState;
  presentation?: "window" | "menu";
  openRequest?: { path: string; sequence: number };
  onDismiss?: () => void;
  onLocationChange?: (path: string) => void;
  onOpenInNewPanel?: (path: string) => void;
};

export const HOME = "home";
type FixtureEntry = { path: string; name: string; isDir: boolean; sizeBytes: number | null; modifiedUnixMs: number | null; kind: string };
const placeIcons: Record<string, NextIconName> = { desktop: "desktop", downloads: "arrow-down", documents: "text", pictures: "image" };
export const places: Place[] = browserFixture.home.places.map((place) => ({
  name: place.name, path: place.path, icon: placeIcons[place.kind] ?? "folder-closed", detail: place.path.slice(place.path.lastIndexOf("\\") + 1)
}));
function formatFixtureBytes(bytes: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let size = bytes;
  let unit = 0;
  while (size >= 1024 && unit < units.length - 1) { size /= 1024; unit += 1; }
  return `${unit === 0 ? bytes : size.toFixed(size >= 100 ? 0 : size >= 10 ? 1 : 2)} ${units[unit]}`;
}
function formatFixtureDate(timestamp: number | null): string {
  if (timestamp == null) return "—";
  const date = new Date(timestamp);
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}/${pad(date.getMonth() + 1)}/${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}
export const drives: Drive[] = browserFixture.home.drives.map((drive) => ({
  name: drive.name, path: drive.path, kind: drive.system ? "本地磁盘 · 系统" : drive.kind === "fixed" ? "本地磁盘" : "云端磁盘",
  system: drive.system, cloud: drive.kind === "network",
  ...(drive.capacity ? { free: formatFixtureBytes(drive.capacity.freeBytes), total: formatFixtureBytes(drive.capacity.totalBytes), used: 1 - drive.capacity.freeBytes / drive.capacity.totalBytes } : {})
}));
function projectEntry(entry: FixtureEntry): Entry {
  const extension = entry.name.split(".").pop()?.toLowerCase() ?? "";
  const labels: Record<string, string> = { txt: "文本文档", md: "Markdown 文档", docx: "Word 文档", pdf: "PDF 文档", png: "PNG 图像", jpg: "JPEG 图像", zip: "ZIP 压缩文件", url: "Internet 快捷方式" };
  const icons: Record<string, NextIconName> = { image: "image", video: "image", code: "code", pdf: "text", link: "link" };
  return { name: entry.name, folder: entry.isDir, bytes: entry.sizeBytes ?? undefined, modified: formatFixtureDate(entry.modifiedUnixMs),
    kind: entry.isDir ? "文件夹" : labels[extension] ?? "文件", size: entry.sizeBytes == null ? undefined : formatFixtureBytes(entry.sizeBytes),
    icon: entry.isDir ? "folder-closed" : icons[entry.kind] ?? (extension === "txt" || extension === "docx" ? "text" : "file") };
}
// The same versioned, fictional data is embedded by the native visual fixture.
// This stage never discovers a host or accesses real files or the clipboard.
export const directories: Record<string, Entry[]> = Object.fromEntries(Object.entries(browserFixture.directories).map(([path, entries]) => [path, entries.map(projectEntry)]));
export const errorMessages: Record<string, string> = browserFixture.errors;
const errorPaths = new Set(Object.keys(errorMessages));
const knownFolderPaths = new Set([...Object.keys(directories), ...Object.entries(directories).flatMap(([path, entries]) => entries.filter((entry) => entry.folder).map((entry) => joinPath(path, entry.name)))]);

export function normalizePath(value: string): string {
  const trimmed = value.trim().replace(/\//g, "\\");
  if (!trimmed || /^(home|主页|此电脑)$/i.test(trimmed)) return HOME;
  const path = /^[A-Za-z]:\\?$/.test(trimmed) ? `${trimmed[0].toUpperCase()}:\\` : trimmed.replace(/\\+$/, "");
  const known = [...knownFolderPaths, ...errorPaths].find((candidate) => candidate.toLowerCase() === path.toLowerCase());
  return known ?? path;
}
export function parentPath(path: string): string {
  if (path === HOME || /^[A-Za-z]:\\$/.test(path)) return HOME;
  const index = path.lastIndexOf("\\");
  return index <= 2 ? `${path.slice(0, 2)}\\` : path.slice(0, index);
}
export function joinPath(path: string, name: string): string { return `${path.replace(/\\$/, "")}\\${name}`; }
export function locationName(path: string): string {
  if (path === HOME) return "主页";
  return places.find((place) => place.path === path)?.name ?? drives.find((drive) => drive.path === path)?.name ?? (path.slice(path.lastIndexOf("\\") + 1) || path);
}
export function DriveIcon({ system = false, cloud = false, small = false }: { system?: boolean; cloud?: boolean; small?: boolean }): JSX.Element {
  return <svg className={`fe-drive-icon${small ? " is-small" : ""}${cloud ? " is-cloud" : ""}`} viewBox="0 0 48 42" fill="none" aria-hidden="true">
    {cloud ? <path d="M13 32h23a8 8 0 0 0 1-16 12 12 0 0 0-23-3A9.5 9.5 0 0 0 13 32Z" fill="currentColor" fillOpacity=".15" stroke="currentColor" strokeWidth="1.7" /> : <>
      <path d="m8 13-4 17h40l-4-17a4 4 0 0 0-4-3H12a4 4 0 0 0-4 3Z" fill="currentColor" fillOpacity=".08" stroke="currentColor" strokeWidth="1.5" />
      <rect x="4" y="27" width="40" height="11" rx="3" fill="var(--gpui-surface)" stroke="currentColor" strokeWidth="1.5" />
      <path d="M11 32.5h12" stroke="currentColor" strokeOpacity=".45" strokeWidth="1.5" strokeLinecap="round" /><circle cx="37" cy="32.5" r="1.7" fill="var(--gpui-accent)" />
      {system && <g fill="var(--gpui-accent)"><path d="M17 13h6v6h-6zM25 13h6v6h-6zM17 21h6v6h-6zM25 21h6v6h-6z" /></g>}
    </>}
  </svg>;
}

export type BrowserOptions = {
  view: "details" | "list" | "grid";
  sort: "name" | "modified" | "kind" | "bytes";
  descending: boolean;
  info: boolean;
  sidebar?: boolean;
};
export const initialBrowserOptions: BrowserOptions = { view: "details", sort: "name", descending: false, info: false };
const fields = [["name", "名称"], ["modified", "修改日期"], ["kind", "类型"], ["bytes", "大小"]] as const;
type DisplayProps = { options: BrowserOptions; change: (options: BrowserOptions) => void };

export function browserSort(entries: Entry[], options: BrowserOptions): Entry[] {
  const { sort, descending } = options;
  return [...entries].sort((a, b) => {
    if (!!a.folder !== !!b.folder) return a.folder ? -1 : 1;
    const x = a[sort] ?? 0, y = b[sort] ?? 0;
    const result = x < y ? -1 : x > y ? 1 : 0;
    return (descending ? -result : result) || a.name.localeCompare(b.name, "zh-CN", { numeric: true });
  });
}

function byField(options: BrowserOptions, sort: BrowserOptions["sort"]): BrowserOptions {
  return { ...options, sort, descending: options.sort === sort ? !options.descending : sort === "modified" || sort === "bytes" };
}

export function BrowserTools({ options, change }: DisplayProps): JSX.Element {
  const sortMenu = useRef<HTMLDetailsElement>(null);
  return <div className="fe-tools">
    <details ref={sortMenu} onBlur={(event) => { if (!event.currentTarget.contains(event.relatedTarget)) event.currentTarget.open = false; }}
      onKeyDown={(event) => { if (event.key === "Escape" && event.currentTarget.open) { event.stopPropagation(); event.currentTarget.open = false; } }}>
      <summary title="排序" aria-label="排序"><NextIcon name="sort" size={16} /></summary>
      <div>{fields.map(([key, name]) => <button type="button" key={key} aria-pressed={options.sort === key}
        onClick={() => { change(byField(options, key)); if (sortMenu.current) sortMenu.current.open = false; }}>
        <NextIcon name={options.sort === key ? options.descending ? "arrow-down" : "arrow-up" : "sort"} size={14} />{name}
      </button>)}</div>
    </details>
    {([["details", "详细信息", "list"], ["list", "紧凑列表", "list"], ["grid", "大图标", "all"]] as const).map(([view, title, icon]) =>
      <button type="button" key={view} title={title} aria-label={title} aria-pressed={options.view === view}
        onClick={() => change({ ...options, view })}>{view === "details" ? <span className="fe-details-icon" /> : <NextIcon name={icon} size={15} />}</button>)}
    <button type="button" title="预览和信息（空格）" aria-label="预览和信息" aria-pressed={options.info}
      onClick={() => change({ ...options, info: !options.info })}><NextIcon name="panel-right" size={16} /></button>
  </div>;
}

export function BrowserColumns({ options, change, table }: DisplayProps & { table?: boolean }): JSX.Element {
  const Cell = table ? "th" : "span";
  return <>{fields.map(([key, name]) => <Cell key={key} aria-sort={table && options.sort === key ? options.descending ? "descending" : "ascending" : undefined}>
    <button type="button" onClick={() => change(byField(options, key))}>{name}
      {options.sort === key && <NextIcon name={options.descending ? "arrow-down" : "arrow-up"} size={11} />}</button>
  </Cell>)}</>;
}

export function BrowserSidebar({ location, navigate, history, options }: {
  location: string; navigate: (path: string) => void; history: string[]; options: BrowserOptions;
}): JSX.Element {
  const recent = [...new Set(history.filter(path => path !== HOME && path !== location).reverse())].slice(0, 6);
  return <nav className="fe-rail" data-open={options.sidebar} aria-label="文件位置">
    <button type="button" aria-current={location === HOME} onClick={() => navigate(HOME)}><NextIcon name="desktop" size={16} />主页</button>
    <strong>常用位置</strong>
    <div>{places.map(place => <button type="button" key={place.path} title={place.path} aria-current={location === place.path}
      onClick={() => navigate(place.path)}><NextIcon name={place.icon} size={17} />{place.name}</button>)}</div>
    <strong>此电脑</strong>
    {drives.map(drive => <button type="button" key={drive.path} title={drive.name} aria-current={location.startsWith(drive.path)} onClick={() => navigate(drive.path)}>
      <DriveIcon small cloud={drive.cloud} /><span>{drive.path.slice(0, 2)} {drive.name.replace(/ \(.+\)$/, "")}
      {drive.used != null && <i style={{ width: `${100 * drive.used}%`, background: drive.used >= .9 ? "var(--gpui-error)" : "var(--gpui-accent)" }} />}</span>
    </button>)}
    {!!recent.length && <strong>最近访问</strong>}
    {recent.map(path => <button type="button" key={path} title={path} onClick={() => navigate(path)}><NextIcon name="folder-closed" size={14} /><span>{locationName(path)}</span></button>)}
  </nav>;
}

// Use the same embedded samples as the isolated GPUI preview. Fixture
// filenames are never resolved against the local filesystem.
const previewImage = new URL("../../../ui-design/assets/clip-main-thumbnail.png", import.meta.url).href;
const previewText = "# 项目资料\n\n## 设计稿\n- 界面参考图\n- 图标与配色\n\n## 交付\n- 核对深色与浅色主题\n- 检查窄窗口布局";

export function BrowserInfo({ location, entry, close }: { location: string; entry?: Entry; close: () => void }): JSX.Element {
  const path = entry ? joinPath(location, entry.name) : location;
  const image = !entry?.folder && entry?.icon === "image";
  const text = !entry?.folder && !!entry?.name.match(/\.(?:txt|md|log|json|csv|rs|js|ts)$/i);
  const viewer = useRef<HTMLDialogElement>(null);
  return <aside className={`fe-info${image || text ? " has-preview" : ""}`}>
    {image ? <>
      <button type="button" className="fe-preview-image" aria-label="放大图片" onClick={() => viewer.current?.showModal()}>
        <img src={previewImage} alt={entry.name} />
      </button>
      <dialog ref={viewer} className="fe-picture" aria-label={entry.name} onClick={() => viewer.current?.close()}
        onKeyDown={event => {
          event.stopPropagation();
          if (event.key === " " || event.key === "Enter") { event.preventDefault(); viewer.current?.close(); }
        }}>
        <header>{entry.name}<button type="button" aria-label="收起图片"><NextIcon name="close" size={16} /></button></header>
        <img src={previewImage} alt={entry.name} />
      </dialog>
    </> : text ? <pre className="fe-preview-text">{previewText}</pre> : <NextIcon name={entry?.icon ?? "folder-closed"} size={34} />}
    <div><strong>{entry?.name ?? locationName(location)}</strong>
      {image && <span>320 × 180 px</span>}
      {text && <span>{entry?.name.endsWith(".md") ? "Markdown" : "Text"} · UTF-8</span>}
      <span>{[entry?.kind ?? "文件夹", entry?.size].filter(Boolean).join(" · ")}</span>
      {entry?.modified && <span>{entry.modified}</span>}<span title={path}>{path}</span>
    </div>
    <button type="button" className="fe-info-close" aria-label="关闭预览" onClick={close}><NextIcon name="close" size={13} /></button>
  </aside>;
}

export function toggleSidebar(panel: HTMLElement, options: BrowserOptions): BrowserOptions {
  return { ...options, sidebar: !panel.querySelector<HTMLElement>(".fe-rail")?.offsetWidth };
}

/** Isolated preview of the GPUI file window. */
export function GpuiAlignmentFileExplorerStage({ initialLocation = HOME, previewState = "ready", presentation = "window", openRequest, onDismiss, onLocationChange, onOpenInNewPanel }: Props): JSX.Element {
  const [history, setHistory] = useState([normalizePath(initialLocation)]);
  const [historyIndex, setHistoryIndex] = useState(0);
  const [options, change] = useState(initialBrowserOptions);
  const filterRef = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState<string>();
  const [pathEditing, setPathEditing] = useState(false);
  const [pathDraft, setPathDraft] = useState("");
  const [notice, setNotice] = useState("");
  const rootRef = useRef<HTMLDivElement>(null);
  const pathRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const composingRef = useRef(false);
  const lastOpenRequest = useRef<number>();
  const locationCallback = useRef(onLocationChange);
  locationCallback.current = onLocationChange;
  const location = history[historyIndex] ?? HOME;
  const isHome = location === HOME;
  const available = isHome || knownFolderPaths.has(location);
  const isError = previewState === "error" || errorPaths.has(location) || !available;
  const allEntries = directories[location] ?? [];
  const entries = useMemo(() => previewState === "empty" ? [] : browserSort(allEntries.filter((entry) => entry.name.toLowerCase().includes(query.trim().toLowerCase())), options),
    [allEntries, query, previewState, options]);
  const visiblePlaces = places.filter((place) => `${place.name} ${place.detail}`.toLowerCase().includes(query.trim().toLowerCase()));
  const visibleDrives = drives.filter((drive) => drive.name.toLowerCase().includes(query.trim().toLowerCase()));
  const itemCount = previewState === "empty" ? 0 : isHome ? visiblePlaces.length + visibleDrives.length : entries.length;

  useEffect(() => { setHistory([normalizePath(initialLocation)]); setHistoryIndex(0); }, [initialLocation]);
  useEffect(() => { setQuery(""); setSelected(undefined); setPathEditing(false); setNotice(""); listRef.current?.scrollTo({ top: 0 }); }, [location]);
  useEffect(() => { locationCallback.current?.(location === HOME ? "" : location); }, [location]);
  useEffect(() => { if (pathEditing) { pathRef.current?.focus(); pathRef.current?.select(); } }, [pathEditing]);
  const navigate = (path: string) => {
    const next = normalizePath(path);
    setPathEditing(false);
    if (next !== location) { setHistory([...history.slice(0, historyIndex + 1), next]); setHistoryIndex(historyIndex + 1); }
    rootRef.current?.focus();
  };
  // A menu command is an explicit navigation, even if the same path was
  // requested before. Hiding this mounted stage never changes the request.
  useEffect(() => {
    if (!openRequest || lastOpenRequest.current === openRequest.sequence) return;
    lastOpenRequest.current = openRequest.sequence;
    navigate(openRequest.path);
  }, [openRequest?.sequence]);
  const back = () => { if (historyIndex > 0) setHistoryIndex(historyIndex - 1); };
  const forward = () => { if (historyIndex < history.length - 1) setHistoryIndex(historyIndex + 1); };
  const editPath = () => { setPathDraft(isHome ? "主页" : location); setPathEditing(true); };
  const openEntry = (entry: Entry) => entry.folder ? navigate(joinPath(location, entry.name)) : setNotice(`演示：使用默认应用打开「${entry.name}」`);
  const breadcrumbs = isHome ? [] : location.replace(/\\$/, "").split("\\").map((part, index, parts) => ({
    label: index === 0 ? `${part.slice(0, 1)}:` : part,
    path: index === 0 ? `${part}\\` : parts.slice(0, index + 1).join("\\")
  }));
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.nativeEvent.isComposing || composingRef.current || event.key === "Process" || event.keyCode === 229) return;
    const target = event.target as HTMLElement;
    const editing = !!target.closest("input, textarea, [contenteditable=true]");
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "l") { event.preventDefault(); event.stopPropagation(); editPath(); return; }
    if (event.ctrlKey && event.key.toLowerCase() === "f") { event.preventDefault(); filterRef.current?.focus(); return; }
    if (!editing && !isHome && event.key === " " && !target.closest("button,summary")) { event.preventDefault(); change({ ...options, info: !options.info }); return; }
    if (event.altKey && ["ArrowLeft", "ArrowRight", "ArrowUp"].includes(event.key)) {
      event.preventDefault(); event.stopPropagation();
      if (event.key === "ArrowLeft") back(); else if (event.key === "ArrowRight") forward(); else if (!isHome) navigate(parentPath(location));
      return;
    }
    if (event.key === "Escape" && !event.ctrlKey && !event.altKey && !event.metaKey && !event.shiftKey && onDismiss) {
      event.preventDefault(); event.stopPropagation();
      if (target.closest(".fe-filter")) { setQuery(""); setSelected(undefined); rootRef.current?.focus(); }
      else onDismiss();
      return;
    }
    if (editing || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
    if (event.key === "Backspace" && !isHome) { event.preventDefault(); event.stopPropagation(); navigate(parentPath(location)); }
    if (["ArrowDown", "ArrowUp"].includes(event.key) && entries.length && !isHome) {
      event.preventDefault(); event.stopPropagation();
      const index = entries.findIndex((entry) => entry.name === selected);
      const next = Math.max(0, Math.min(entries.length - 1, index + (event.key === "ArrowDown" ? 1 : -1)));
      setSelected(entries[next].name);
      listRef.current?.querySelectorAll("tbody tr")[next]?.scrollIntoView({ block: "nearest" });
    }
    if (event.key === "Enter" && selected && !target.closest("button")) {
      const entry = entries.find((candidate) => candidate.name === selected);
      if (entry) { event.preventDefault(); event.stopPropagation(); openEntry(entry); }
    }
  };

  return <div className={`file-explorer-preview${presentation === "menu" ? " file-explorer-preview--menu" : ""}`} data-file-browser-presentation={presentation} ref={rootRef} tabIndex={0} onKeyDown={onKeyDown}
    style={Object.fromEntries(Object.entries(tokens.fileBrowserProposal).map(([key, value]) => [`--fe-${key}`, `${value}px`])) as CSSProperties}
    onCompositionStart={() => { composingRef.current = true; }} onCompositionEnd={() => { composingRef.current = false; }}>
    <header className="fe-titlebar">
      {presentation === "window" && <span className="fe-app-icon"><NextIcon name="folder-open" size={17} /></span>}
      <div className="fe-navigation-buttons">
        <button type="button" className="fe-icon-button" disabled={historyIndex === 0} aria-label="后退" onClick={back}><NextIcon name="chevron-left" /></button>
        <button type="button" className="fe-icon-button" disabled={historyIndex >= history.length - 1} aria-label="前进" onClick={forward}><NextIcon name="chevron-right" /></button>
        <button type="button" className="fe-icon-button" aria-label="刷新" onClick={() => { setSelected(undefined); listRef.current?.scrollTo(0, 0); }}><NextIcon name="refresh" /></button>
        <button type="button" className="fe-icon-button fe-toggle" aria-label="切换侧栏" onClick={() => change(toggleSidebar(rootRef.current!, options))}><NextIcon name="layout-sidebar" /></button>
      </div>
      <span className="fe-title-drag" />
      <label className="fe-filter"><NextIcon name="search" size={15} /><input ref={filterRef} aria-label={isHome ? "筛选主页位置" : "筛选当前目录名称"} placeholder={isHome ? "筛选主页位置  (Ctrl+F)" : "筛选当前目录  (Ctrl+F)"} value={query} onChange={(event) => { setQuery(event.target.value); setSelected(undefined); }} />
        {query && <button type="button" aria-label="清除筛选" onClick={() => setQuery("")}><NextIcon name="close" size={12} /></button>}
      </label>
      <span className="fe-title-drag" />
      {presentation === "window" && <div className="fe-window-actions">
        <button type="button" title="最小化" aria-label="最小化" onClick={() => setNotice("演示：最小化文件窗口")}><span className="fe-minimize" /></button>
        <button type="button" title="最大化" aria-label="最大化" onClick={() => setNotice("演示：最大化文件窗口")}><span className="fe-maximize" /></button>
        <button type="button" title="关闭" aria-label="关闭文件窗口" onClick={() => setNotice("演示：关闭文件窗口，超级菜单仍可继续使用")}><NextIcon name="close" size={15} /></button>
      </div>}
    </header>
    <div className="fe-body">
      <BrowserSidebar options={options} navigate={navigate} history={history.slice(0, historyIndex)} location={location} />
      <div className="fe-sheet">
      <div className="fe-navigation">
        <button type="button" className="fe-icon-button" disabled={isHome} aria-label="上一级" title="上一级（Alt+↑）" onClick={() => navigate(parentPath(location))}><NextIcon name="arrow-up" /></button>
        <div className={`fe-address${pathEditing ? " is-editing" : ""}`} onDoubleClick={editPath}>
        {pathEditing ? <input ref={pathRef} aria-label="文件夹路径" value={pathDraft} onChange={(event) => setPathDraft(event.target.value)}
          onBlur={() => setPathEditing(false)} onKeyDown={(event) => {
            if (event.nativeEvent.isComposing || composingRef.current || event.keyCode === 229) return;
            if (event.key === "Enter") { event.preventDefault(); event.stopPropagation(); navigate(pathDraft); }
            if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); setPathEditing(false); rootRef.current?.focus(); }
          }} /> : <>
          <button type="button" className="fe-address-home" aria-label="回到主页" onClick={() => navigate(HOME)}><NextIcon name="desktop" size={15} /></button>
          {isHome ? <button type="button" className="fe-crumb" onClick={editPath}>主页</button> : breadcrumbs.map((crumb) => <span className="fe-crumb-pair" key={crumb.path}><NextIcon name="chevron-right" size={12} /><button type="button" className="fe-crumb" title={crumb.path} onClick={() => navigate(crumb.path)}>{crumb.label}</button></span>)}
          <button type="button" className="fe-address-edit" aria-label="输入路径" title="输入路径（Ctrl+L）" onClick={editPath}><NextIcon name="edit" size={13} /></button>
        </>}
      </div>
      {!isHome && <BrowserTools options={options} change={change} />}
      </div>
      <div className="fe-content">
      <main className={`fe-main${isHome ? " is-home" : ""}`} ref={listRef} aria-label={isHome ? "文件主页" : `${locationName(location)}中的文件`}>
        {previewState === "loading" ? <div className="fe-empty" role="status"><span className="fe-loading-ring" /><strong>正在读取{isHome ? "位置" : "目录"}…</strong><p>文件列表会在读取完成后显示</p></div>
          : isError ? <div className="fe-empty"><NextIcon name="folder-closed" size={34} /><strong>{location === "G:\\" ? "云端磁盘暂不可用" : "无法访问此位置"}</strong><p>{errorMessages[location] ?? "这个路径不在演示目录中，或当前不可访问。"}</p><code>{isHome ? "主页" : location}</code><div><button type="button" onClick={() => navigate(parentPath(location))}>返回上一级</button><button type="button" onClick={() => setNotice("演示：已重新尝试，此位置仍暂不可用")}><NextIcon name="refresh" size={14} />重试</button></div></div>
          : isHome && previewState !== "empty" ? <>
            <section className="fe-home-section"><h2>常用位置</h2><div className="fe-place-grid">{visiblePlaces.map((place) => <button type="button" className="fe-place" key={place.path} onClick={() => navigate(place.path)}><span className={`fe-place-icon${place.name === "下载" ? " fe-download-icon" : ""}`}><NextIcon name={place.icon} size={23} /></span><span><strong>{place.name}</strong><small>{place.detail}</small></span><NextIcon name="chevron-right" size={13} /></button>)}</div></section>
            <section className="fe-home-section"><h2>设备和驱动器 <span>{visibleDrives.length}</span></h2><div className="fe-drive-grid">{visibleDrives.map((drive) => <button type="button" className={`fe-drive${drive.cloud ? " is-cloud" : ""}`} key={drive.path} onClick={() => navigate(drive.path)}><DriveIcon system={drive.system} cloud={drive.cloud} /><div className="fe-drive-info"><strong>{drive.name}</strong><small className="fe-drive-kind">{drive.kind}</small>{drive.used != null ? <><span className={`fe-capacity${drive.used >= 0.9 ? " is-low" : ""}`} role="meter" aria-label={`${drive.name}已用空间`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(drive.used * 100)}><i style={{ width: `${drive.used * 100}%` }} /></span><span className="fe-capacity-caption"><b>{drive.free} 可用</b><span>共 {drive.total}</span></span></> : <span className="fe-capacity-unknown">未读取容量</span>}</div><NextIcon name="chevron-right" size={14} /></button>)}</div></section>
            {itemCount === 0 && <div className="fe-home-no-match">没有匹配的位置 <button type="button" onClick={() => setQuery("")}>清除筛选</button></div>}
            <div className="fe-home-hint"><NextIcon name="keyboard" size={15} /><span>Ctrl+L 输入路径<span className="fe-hint-separator">·</span>Alt+← 返回</span></div>
          </> : <div className="fe-directory">
            <table className={`fe-files fe-${options.view}`}><thead><tr><BrowserColumns table options={options} change={change} /></tr></thead><tbody>{entries.map((entry) => <tr key={entry.name} className={selected === entry.name ? "is-selected" : ""} aria-selected={selected === entry.name} tabIndex={0} onClick={() => setSelected(entry.name)} onFocus={() => setSelected(entry.name)} onDoubleClick={() => openEntry(entry)}><td><div className={`fe-entry-name${entry.folder ? " is-folder" : ""}`}><NextIcon name={entry.folder ? "folder-closed" : entry.icon ?? "file"} size={19} /><span title={entry.name}>{entry.name}</span>{entry.folder && onOpenInNewPanel && <button type="button" className="fe-open-panel" aria-label={`在新面板中打开 ${entry.name}`} title="在新面板中打开" onMouseDown={(event) => event.stopPropagation()} onClick={(event) => { event.stopPropagation(); if (event.detail <= 1) onOpenInNewPanel(joinPath(location, entry.name)); }} onDoubleClick={(event) => { event.preventDefault(); event.stopPropagation(); }}><NextIcon name="open-panel" size={14} /></button>}</div></td><td>{entry.modified}</td><td>{entry.kind}</td><td>{entry.size ?? "—"}</td></tr>)}</tbody></table>
            {entries.length === 0 && <div className="fe-empty fe-directory-empty"><NextIcon name={query ? "search" : "folder-open"} size={33} /><strong>{query ? "没有匹配的文件" : "此文件夹为空"}</strong><p>{query ? "只筛选当前目录中的名称，不搜索子文件夹。" : "可以继续浏览左侧的其他位置。"}</p>{query && <button type="button" onClick={() => setQuery("")}>清除筛选</button>}</div>}
          </div>}
      </main>
      {!isHome && options.info && <BrowserInfo location={location} entry={entries.find(item => item.name === selected)} close={() => change({ ...options, info: false })} />}
      </div>
    {notice && <div className="fe-notice" role="status"><span>{notice}</span><button type="button" aria-label="关闭提示" onClick={() => setNotice("")}><NextIcon name="close" size={13} /></button></div>}
    <footer className="fe-status"><span>{previewState === "loading" ? "正在读取…" : isError ? "位置不可用" : `${itemCount} 个项目`}{selected && !isError ? <span className="fe-status-selected">已选中 1 项</span> : null}</span><span>{isHome ? "单击位置进入" : "空格 预览 · 双击打开"}</span></footer>
      </div>
    </div>
  </div>;
}
