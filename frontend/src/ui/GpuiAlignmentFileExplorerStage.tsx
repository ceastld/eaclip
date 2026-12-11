import { useEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent } from "react";
import tokens from "../../../ui-design/clip-main.tokens.json";
import browserFixture from "../../../ui-design/file-browser.fixture.json";
import { NextIcon, type NextIconName } from "./GpuiAlignmentNextStage";
import "./GpuiAlignmentFileExplorerStage.css";

type PreviewState = "ready" | "loading" | "empty" | "error";
export type Entry = { name: string; folder?: boolean; modified: string; kind: string; size?: string; icon?: NextIconName };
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
  return { name: entry.name, folder: entry.isDir, modified: formatFixtureDate(entry.modifiedUnixMs),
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

/** Local, fixed-data proposal for a future GPUI file window. */
export function GpuiAlignmentFileExplorerStage({ initialLocation = HOME, previewState = "ready", presentation = "window", openRequest, onDismiss, onLocationChange, onOpenInNewPanel }: Props): JSX.Element {
  const [history, setHistory] = useState([normalizePath(initialLocation)]);
  const [historyIndex, setHistoryIndex] = useState(0);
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
  const entries = useMemo(() => previewState === "empty" ? [] : allEntries.filter((entry) => entry.name.toLocaleLowerCase().includes(query.trim().toLocaleLowerCase()))
    .sort((left, right) => Number(!!right.folder) - Number(!!left.folder) || left.name.localeCompare(right.name, "zh-CN", { numeric: true })), [allEntries, query, previewState]);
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
    {presentation === "window" && <header className="fe-titlebar">
      <span className="fe-app-icon"><NextIcon name="folder-open" size={17} /></span><strong>文件</strong>
      <span className="fe-title-location">{locationName(location)}</span>
      <span className="fe-title-drag" />
      <div className="fe-window-actions">
        <button type="button" title="最小化" aria-label="最小化" onClick={() => setNotice("演示：最小化文件窗口")}><span className="fe-minimize" /></button>
        <button type="button" title="最大化" aria-label="最大化" onClick={() => setNotice("演示：最大化文件窗口")}><span className="fe-maximize" /></button>
        <button type="button" title="关闭" aria-label="关闭文件窗口" onClick={() => setNotice("演示：关闭文件窗口，超级菜单仍可继续使用")}><NextIcon name="close" size={15} /></button>
      </div>
    </header>}
    <div className="fe-navigation">
      <div className="fe-navigation-buttons">
        <button type="button" className="fe-icon-button" disabled={historyIndex === 0} aria-label="后退" title="后退（Alt+←）" onClick={back}><NextIcon name="chevron-left" /></button>
        <button type="button" className="fe-icon-button" disabled={historyIndex === history.length - 1} aria-label="前进" title="前进（Alt+→）" onClick={forward}><NextIcon name="chevron-right" /></button>
        <button type="button" className="fe-icon-button" disabled={isHome} aria-label="上一级" title="上一级（Alt+↑）" onClick={() => navigate(parentPath(location))}><NextIcon name="arrow-up" /></button>
      </div>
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
      <label className="fe-filter"><NextIcon name="search" size={15} /><input aria-label={isHome ? "筛选主页位置" : "筛选当前目录名称"} placeholder={isHome ? "筛选主页位置" : "筛选当前目录名称"} value={query} onChange={(event) => { setQuery(event.target.value); setSelected(undefined); }} />
        {query && <button type="button" aria-label="清除筛选" onClick={() => setQuery("")}><NextIcon name="close" size={12} /></button>}
      </label>
    </div>
    <div className="fe-body">
      <nav className="fe-sidebar" aria-label="文件位置">
        <button type="button" className={isHome ? "is-active" : ""} aria-current={isHome ? "page" : undefined} onClick={() => navigate(HOME)}><NextIcon name="all" size={17} /><span>主页</span></button>
        <div className="fe-sidebar-label">常用位置</div>
        {places.map((place) => <button type="button" key={place.path} className={location === place.path ? "is-active" : ""} aria-current={location === place.path ? "page" : undefined} onClick={() => navigate(place.path)}><span className={place.name === "下载" ? "fe-download-icon" : ""}><NextIcon name={place.icon} size={17} /></span><span>{place.name}</span></button>)}
        <div className="fe-sidebar-label">磁盘</div>
        {drives.map((drive) => <button type="button" key={drive.path} className={location.startsWith(drive.path) ? "is-active" : ""} onClick={() => navigate(drive.path)} title={drive.name}><DriveIcon small cloud={drive.cloud} /><span>{drive.name}</span></button>)}
      </nav>
      <main className={`fe-main${isHome ? " is-home" : ""}`} ref={listRef} aria-label={isHome ? "文件主页" : `${locationName(location)}中的文件`}>
        {previewState === "loading" ? <div className="fe-empty" role="status"><span className="fe-loading-ring" /><strong>正在读取{isHome ? "位置" : "目录"}…</strong><p>文件列表会在读取完成后显示</p></div>
          : isError ? <div className="fe-empty"><NextIcon name="folder-closed" size={34} /><strong>{location === "G:\\" ? "云端磁盘暂不可用" : "无法访问此位置"}</strong><p>{errorMessages[location] ?? "这个路径不在演示目录中，或当前不可访问。"}</p><code>{isHome ? "主页" : location}</code><div><button type="button" onClick={() => navigate(parentPath(location))}>返回上一级</button><button type="button" onClick={() => setNotice("演示：已重新尝试，此位置仍暂不可用")}><NextIcon name="refresh" size={14} />重试</button></div></div>
          : isHome && previewState !== "empty" ? <>
            <section className="fe-home-section"><h2>常用位置</h2><div className="fe-place-grid">{visiblePlaces.map((place) => <button type="button" className="fe-place" key={place.path} onClick={() => navigate(place.path)}><span className={`fe-place-icon${place.name === "下载" ? " fe-download-icon" : ""}`}><NextIcon name={place.icon} size={23} /></span><span><strong>{place.name}</strong><small>{place.detail}</small></span><NextIcon name="chevron-right" size={13} /></button>)}</div></section>
            <section className="fe-home-section"><h2>设备和驱动器 <span>{visibleDrives.length}</span></h2><div className="fe-drive-grid">{visibleDrives.map((drive) => <button type="button" className={`fe-drive${drive.cloud ? " is-cloud" : ""}`} key={drive.path} onClick={() => navigate(drive.path)}><DriveIcon system={drive.system} cloud={drive.cloud} /><div className="fe-drive-info"><strong>{drive.name}</strong><small className="fe-drive-kind">{drive.kind}</small>{drive.used != null ? <><span className={`fe-capacity${drive.used >= 0.9 ? " is-low" : ""}`} role="meter" aria-label={`${drive.name}已用空间`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(drive.used * 100)}><i style={{ width: `${drive.used * 100}%` }} /></span><span className="fe-capacity-caption"><b>{drive.free} 可用</b><span>共 {drive.total}</span></span></> : <span className="fe-capacity-unknown">未读取容量</span>}</div><NextIcon name="chevron-right" size={14} /></button>)}</div></section>
            {itemCount === 0 && <div className="fe-home-no-match">没有匹配的位置 <button type="button" onClick={() => setQuery("")}>清除筛选</button></div>}
            <div className="fe-home-hint"><NextIcon name="keyboard" size={15} /><span>Ctrl+L 输入路径<span className="fe-hint-separator">·</span>Alt+← 返回</span></div>
          </> : <div className="fe-directory">
            <div className="fe-directory-title"><h1>{locationName(location)}</h1><span>{isHome ? "主页" : location}</span></div>
            <table className="fe-files"><thead><tr><th scope="col">名称<NextIcon name="arrow-up" size={12} /></th><th scope="col">修改日期</th><th scope="col">类型</th><th scope="col">大小</th></tr></thead><tbody>{entries.map((entry) => <tr key={entry.name} className={selected === entry.name ? "is-selected" : ""} aria-selected={selected === entry.name} tabIndex={0} onClick={() => setSelected(entry.name)} onFocus={() => setSelected(entry.name)} onDoubleClick={() => openEntry(entry)}><td><div className="fe-entry-name"><NextIcon name={entry.folder ? "folder-closed" : entry.icon ?? "file"} size={19} /><span title={entry.name}>{entry.name}</span>{entry.folder && onOpenInNewPanel && <button type="button" className="fe-open-panel" aria-label={`在新面板中打开 ${entry.name}`} title="在新面板中打开" onMouseDown={(event) => event.stopPropagation()} onClick={(event) => { event.stopPropagation(); if (event.detail <= 1) onOpenInNewPanel(joinPath(location, entry.name)); }} onDoubleClick={(event) => { event.preventDefault(); event.stopPropagation(); }}><NextIcon name="open-panel" size={14} /></button>}</div></td><td>{entry.modified}</td><td>{entry.kind}</td><td>{entry.size ?? "—"}</td></tr>)}</tbody></table>
            {entries.length === 0 && <div className="fe-empty fe-directory-empty"><NextIcon name={query ? "search" : "folder-open"} size={33} /><strong>{query ? "没有匹配的文件" : "此文件夹为空"}</strong><p>{query ? "只筛选当前目录中的名称，不搜索子文件夹。" : "可以继续浏览左侧的其他位置。"}</p>{query && <button type="button" onClick={() => setQuery("")}>清除筛选</button>}</div>}
          </div>}
      </main>
    </div>
    {notice && <div className="fe-notice" role="status"><span>{notice}</span><button type="button" aria-label="关闭提示" onClick={() => setNotice("")}><NextIcon name="close" size={13} /></button></div>}
    <footer className="fe-status"><span>{previewState === "loading" ? "正在读取…" : isError ? "位置不可用" : `${itemCount} 个项目`}{selected && !isError ? <span className="fe-status-selected">已选中 1 项</span> : null}</span><span>{isHome ? "单击位置进入" : "双击打开 · Backspace 上一级"}</span></footer>
  </div>;
}
