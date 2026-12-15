import { useLayoutEffect, useMemo, useRef, useState } from "react";
import tokens from "../../../ui-design/clip-main.tokens.json";
import { NextIcon, NextTitlebar, StageSearch, OverlayScrollArea, type NextIconName, type StageView, type TitlebarUpdateNotice } from "./GpuiAlignmentNextStage";

import { findFolder, findParent, flatten, folderBranch, label, openCloudFavoritesEditor, useFavoritePreview, type FavoriteKind as Kind, type FavoriteNode as Node } from "./gpuiFavoritePreview";
import { useFavoriteRowActions, FAVORITE_HOVER_KEYS as HOVER_KEYS } from "./GpuiFavoriteRowActions";
import { GpuiFavoriteTextEditor } from "./GpuiFavoriteTextEditor";
import { GpuiFavoriteContent } from "./GpuiFavoriteContent";

const layout = tokens.layout;

// Favorites proposal stage (2026-10-14). Static invented sample data only; it
// never reads the user's favorites. Layout and sort modes mirror GPUI
// (目录＋列表 / 纯树状 / 目录＋树状; 原有顺序 / 更新时间 / 名称).

export type Layout = "sidebar-list" | "sidebar-tree" | "tree" | "list";
type Sort = "order" | "updated" | "name";
// Two independent switches: the bottom-left sidebar toggle and the list/tree toggle.
export const LAYOUTS: readonly [Layout, string][] = [
  ["sidebar-list", "目录＋列表"], ["sidebar-tree", "目录＋树状"], ["tree", "纯树状"], ["list", "纯列表"]
];
const withSidebar = (layout: Layout, sidebar: boolean): Layout =>
  sidebar ? (layout.endsWith("tree") ? "sidebar-tree" : "sidebar-list") : (layout.endsWith("tree") ? "tree" : "list");
const withTree = (layout: Layout, tree: boolean): Layout =>
  layout.startsWith("sidebar") ? (tree ? "sidebar-tree" : "sidebar-list") : (tree ? "tree" : "list");
const SORTS: readonly [Sort, string][] = [["order", "原有顺序"], ["updated", "更新时间"], ["name", "名称"]];
const TYPES: readonly { id: "all" | Exclude<Kind, "folder">; label: string; icon: NextIconName }[] = [
  { id: "all", label: "全部", icon: "all" },
  { id: "text", label: "文本", icon: "text" },
  { id: "image", label: "图片", icon: "image" },
  { id: "file", label: "文件", icon: "file" },
  { id: "link", label: "链接", icon: "link" }
];
// Grouped by how often each is used; 添加动作 is rare, last and muted.
const ADD_GROUPS: readonly (readonly [string, NextIconName, boolean?][])[] = [
  [["从剪贴板收藏", "clipboard"], ["添加文本", "text"]],
  [["添加文件", "file"], ["添加文件夹", "folder-open"], ["添加当前打开网址", "link"]],
  [["新建收藏夹", "folder-closed"]],
  [["添加动作", "play", true]]
];

// List display settings (saved separately from the clipboard list). Rarely read
// details stay out of the row by default and live in the tooltip.
const KIND_ICON: Record<Kind, NextIconName> = { folder: "folder-closed", text: "text", image: "image", file: "file", link: "link" };

function sorted(nodes: Node[], sort: Sort): Node[] {
  if (sort === "order") return nodes;
  return [...nodes].sort((a, b) => sort === "name" ? label(a).localeCompare(label(b), "zh") : a.updated - b.updated);
}

export function GpuiAlignmentFavoritesStage({ onView, paused, onPausedChange, layoutMode, onLayoutMode, titlebarSearch, updateNotice, initialFolder = "root" }: {
  onView: (view: StageView) => void;
  initialFolder?: string;
  /** Layout lives in the page URL (`layout=`) so the control bar and footer menu agree. */
  layoutMode: Layout;
  onLayoutMode: (layout: Layout) => void;
  paused: boolean;
  onPausedChange: (paused: boolean) => void;
  titlebarSearch: boolean;
  updateNotice?: TitlebarUpdateNotice;
}): JSX.Element {
  const { items, display, setDisplay } = useFavoritePreview();
  const [folder, setFolder] = useState(() => findFolder(items, initialFolder)?.kind === "folder" ? initialFolder : "root");
  const [addingText, setAddingText] = useState(false);
  const [type, setType] = useState<(typeof TYPES)[number]["id"]>("all");
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<Sort>("order");
  const [menu, setMenu] = useState<"add" | "sort" | "display" | null>(null);
  const [selected, setSelected] = useState(folder === "root" ? "f-common" : folder);
  const actions = useFavoriteRowActions(setSelected);
  const [expanded, setExpanded] = useState(() => new Set(["f-common", ...folderBranch(items, folder)]));
  // Sidebar expansion is separate from the content tree's.
  const [sideExpanded, setSideExpanded] = useState(() => new Set(folderBranch(items, folder)));
  // Type chips fall back to icons only when the window is too narrow for their
  // text; focus and typing never reflow the row.
  const toolbarRef = useRef<HTMLDivElement>(null);
  const stripRef = useRef<HTMLDivElement>(null);
  const [compact, setCompact] = useState(false);
  useLayoutEffect(() => {
    const toolbar = toolbarRef.current;
    const strip = stripRef.current;
    if (!toolbar || !strip) return;
    const update = () => {
      const textWidth = Number(strip.dataset.textWidth ?? 0);
      setCompact(textWidth > toolbar.clientWidth - (titlebarSearch ? 0 : layout.searchRestWidth + layout.toolbarGap) - 4);
    };
    update();
    const observer = new ResizeObserver(update);
    observer.observe(toolbar);
    return () => observer.disconnect();
  }, [titlebarSearch]);
  const hasSidebar = layoutMode.startsWith("sidebar");
  const tree = layoutMode.endsWith("tree");

  // Pure tree has no folder sidebar, so it always starts at the root; pure list
  // keeps navigating folders in place (double-click in, 「上级」 back out).
  const scopeId = hasSidebar || !tree ? folder : "root";
  const scope = scopeId === "root" ? items : findFolder(items, scopeId)?.children ?? [];
  const scopeName = scopeId === "root" ? "全部收藏" : findFolder(items, scopeId)?.title ?? "";

  // Rows for the content pane: search and type filters flatten the scope;
  // otherwise list mode shows one level and tree mode expands in place.
  const rows = useMemo(() => {
    const normalized = query.trim().toLowerCase();
    if (normalized || type !== "all") {
      return flatten(scope).filter(({ node }) => node.kind !== "folder"
        && (type === "all" || node.kind === type)
        && (!normalized || `${node.title}\n${node.text ?? ""}`.toLowerCase().includes(normalized)))
        .map(({ node, path }) => ({ node, depth: 0, path }));
    }
    const walk = (nodes: Node[], depth: number): { node: Node; depth: number; path: string[] }[] =>
      sorted(nodes, sort).flatMap((node) => [{ node, depth, path: [] },
        ...(tree && node.children && expanded.has(node.id) ? walk(node.children, depth + 1) : [])]);
    return walk(scope, 0);
  }, [scope, query, type, sort, tree, expanded]);

  const flip = (set: Set<string>, id: string, open?: boolean) => {
    const next = new Set(set);
    if (open ?? !next.has(id)) next.add(id); else next.delete(id);
    return next;
  };
  const toggle = (id: string) => setExpanded((current) => flip(current, id));
  // Single click on a sidebar folder selects and opens it; clicking the
  // selected folder again folds it.
  const pickSidebarFolder = (node: Node) => {
    const hasSubfolders = node.children?.some((child) => child.kind === "folder");
    if (hasSubfolders) setSideExpanded((current) => flip(current, node.id, folder === node.id ? undefined : true));
    setFolder(node.id);
    setSelected("");
  };

  const sidebarFolders = (nodes: Node[], depth: number): JSX.Element[] => nodes
    .filter((node) => node.kind === "folder")
    .flatMap((node) => {
      const hasSubfolders = node.children?.some((child) => child.kind === "folder") ?? false;
      const open = sideExpanded.has(node.id);
      return [
        <button key={node.id} type="button" className={`fav-dir${folder === node.id ? " is-active" : ""}`}
          style={{ paddingLeft: 2 + depth * 8 }} title={node.title} aria-expanded={hasSubfolders ? open : undefined}
          onClick={() => pickSidebarFolder(node)}>
          <NextIcon name={hasSubfolders && open ? "folder-open" : "folder-closed"} />
          <span>{node.title}</span>
        </button>,
        ...(open ? sidebarFolders(node.children ?? [], depth + 1) : [])
      ];
    });

  const row = ({ node, depth, path }: { node: Node; depth: number; path: string[] }) => {
    const isFolder = node.kind === "folder";
    const open = expanded.has(node.id);
    const updated = `更新于 ${node.updated} 天前`;
    const childCount = node.children?.length ?? 0;
    return (
      <li key={`${node.id}-${depth}`} className={`fav-row${isFolder ? " is-folder" : ""}${selected === node.id ? " is-selected" : ""}`}
        style={{ paddingLeft: 12 + depth * 16 }} onContextMenu={(event) => actions.contextMenu(event, node)}
        title={[label(node), isFolder ? `${childCount} 项` : "", updated].filter(Boolean).join(" · ")}
        onClick={() => {
          setSelected(node.id);
          // The whole folder row is the target: tree rows fold in place, list rows open.
          if (isFolder) { if (tree) toggle(node.id); else setFolder(node.id); }
        }}>
        {tree && isFolder
          ? <button type="button" className="fav-kind fav-folder-toggle" aria-label={open ? "收起" : "展开"}
              onClick={(event) => { event.stopPropagation(); toggle(node.id); }}><NextIcon name={open ? "folder-open" : "folder-closed"} /></button>
          : <span className="fav-kind"><NextIcon name={KIND_ICON[node.kind]} /></span>}
        <span className="fav-main">
          <GpuiFavoriteContent node={node} detailed={display.detailed} />
          {path.length > 0 && <span className="fav-path">{path.filter(Boolean).join(" › ")}</span>}
        </span>
        {(display.showTime || (isFolder && (display.showCount || !tree))) && <span className="fav-meta">
          {/* Digits type into the favorites search, so rows carry no shortcut number. */}
          {display.showTime && <span className="fav-time">{node.updated} 天前</span>}
          {isFolder && display.showCount && <span>{childCount}</span>}
          {isFolder && !tree && <NextIcon name="chevron-right" size={12} />}
        </span>}
        {actions.toolbar(node)}
      </li>
    );
  };

  const menuItems = menu === "sort"
      ? SORTS.map(([id, text]) => ({ text, checked: sort === id, run: () => setSort(id) }))
      : [];
  // Counts what the list shows (folders included), so the number matches the rows.
  const leafCount = rows.length;

  return (
    <section className={`gpui-align-stage next-stage fav-stage${titlebarSearch ? " titlebar-search-stage" : ""}`} data-gpui-alignment-stage aria-label="收藏设计舞台">
      <NextTitlebar view="favorites" onView={onView} paused={paused} onPausedChange={onPausedChange}
        search={titlebarSearch ? { view: "favorites", query, onQuery: setQuery } : undefined} updateNotice={updateNotice} />
      <div className="gpui-align-content next-content">
        <div ref={toolbarRef} className="next-toolbar">
          {!titlebarSearch && <StageSearch view="favorites" query={query} onQuery={setQuery} />}
          {/* Text-mode width: one icon chip plus four text chips (measured once). */}
          <div ref={stripRef} className="next-categories" role="tablist" aria-label="收藏类型"
            data-text-width={28 + 4 * 42 + 4 * 2}>
            {TYPES.map((item) => {
              const iconOnly = item.id === "all" || compact;
              return <button key={item.id} type="button" role="tab" aria-selected={type === item.id}
                className={["next-chip", type === item.id ? "is-active" : "", iconOnly ? "is-icon-only" : ""].filter(Boolean).join(" ")}
                title={item.label} aria-label={item.label} onClick={() => setType(item.id)}>
                {iconOnly ? <NextIcon name={item.icon} /> : <span>{item.label}</span>}
              </button>;
            })}
          </div>
        </div>

        <div className={`fav-body${hasSidebar ? " has-sidebar" : ""}`}>
          {hasSidebar && <nav className="fav-sidebar" aria-label="收藏目录">
            <button type="button" className={`fav-dir${folder === "root" ? " is-active" : ""}`}
              title="全部收藏" onClick={() => { setFolder("root"); setSelected(""); }}>
              <NextIcon name="star" /><span>全部</span>
            </button>
            {sidebarFolders(items, 0)}
          </nav>}
          <OverlayScrollArea>
            <ul className="gpui-align-list fav-list" role="listbox" aria-label="收藏内容">
              {!hasSidebar && !tree && scopeId !== "root" && !query && type === "all" &&
                <li className="fav-row fav-up" onClick={() => setFolder(findParent(items, scopeId) ?? "root")}>
                  <span className="fav-kind"><NextIcon name="chevron-right" size={12} /></span>
                  <span className="fav-main"><span className="fav-title">上级</span></span>
                  <span className="fav-meta">{scopeName}</span>
                </li>}
              {rows.map(row)}
              {rows.length === 0 && <li className="gpui-align-empty">{query ? "没有匹配的收藏" : "这个收藏夹还是空的"}</li>}
            </ul>
          </OverlayScrollArea>
        </div>

        {/* Clicking anywhere else closes footer menus, like the native popups. */}
        {menu && <div className="fav-menu-backdrop" onClick={() => setMenu(null)} />}
        <footer className="next-footer fav-footer">
          <button type="button" className={hasSidebar ? "is-on" : ""} aria-pressed={hasSidebar}
            aria-label={hasSidebar ? "隐藏目录栏" : "显示目录栏"} title={hasSidebar ? "隐藏目录栏" : "显示目录栏"}
            onClick={() => onLayoutMode(withSidebar(layoutMode, !hasSidebar))}>
            <NextIcon name="layout-sidebar" />
          </button>
          {/* The sidebar already names the scope; the footer only counts. */}
          <span title={scopeName}>{leafCount} 项</span>
          <span className="gpui-align-footer-spacer" />
          {(["add", "sort"] as const).map((id) =>
            <button key={id} type="button" className={menu === id ? "is-open" : ""} aria-haspopup="menu" aria-expanded={menu === id}
              aria-label={{ add: "添加", sort: "排序" }[id]}
              title={{ add: "添加", sort: `排序：${SORTS.find(([key]) => key === sort)?.[1]}` }[id]}
              onClick={() => setMenu((current) => current === id ? null : id)}>
              <NextIcon name={{ add: "plus", sort: "sort" }[id] as NextIconName} />
            </button>)}
          <button type="button" aria-label={tree ? "切换为列表" : "切换为树状"} title={tree ? "切换为列表" : "切换为树状"}
            onClick={() => onLayoutMode(withTree(layoutMode, !tree))}>
            <NextIcon name={tree ? "list" : "tree"} />
          </button>
          <button type="button" aria-label="打开面板" title="打开面板"><NextIcon name="open-panel" /></button>
          <button type="button" aria-label="打开云端编辑器" title="打开云端编辑器" onClick={openCloudFavoritesEditor}><NextIcon name="cloud" /></button>
          <button type="button" className={menu === "display" ? "is-open" : ""} aria-haspopup="dialog" aria-expanded={menu === "display"}
            aria-label="列表显示设置" title="列表显示设置" onClick={() => setMenu((current) => current === "display" ? null : "display")}>
            <NextIcon name="sliders" />
          </button>
          {titlebarSearch && <button type="button" aria-label="设置" title="设置（含帮助与关于）"><NextIcon name="gear" /></button>}
          {menu === "display" && <div className="next-menu fav-menu fav-display" role="dialog" aria-label="列表显示设置">
            <div className="fav-display-title">样式</div>
            <div className="fav-style-cards">
              {([[false, "简约"], [true, "详细"]] as const).map(([value, text]) =>
                <button key={text} type="button" className={`fav-style-card${display.detailed === value ? " is-active" : ""}`}
                  aria-pressed={display.detailed === value}
                  onClick={() => setDisplay((current) => ({ ...current, detailed: value }))}>
                  {/* Sketch of two rows: one line each, or a title plus a fainter body line. */}
                  <span className="fav-sketch" aria-hidden>
                    {[0, 1].map((line) => <span key={line} className="fav-sketch-row">
                      <i className="fav-sketch-icon" />
                      <span className="fav-sketch-lines"><i />{value && <i className="is-faint" />}</span>
                    </span>)}
                  </span>
                  <span>{text}</span>
                </button>)}
            </div>
            <div className="fav-display-title">行尾信息</div>
            <div className="fav-pills">
              {([["showTime", "更新时间"], ["showCount", "子项数"]] as const).map(([key, text]) =>
                <button key={key} type="button" className={display[key] ? "is-on" : ""} aria-pressed={display[key]}
                  onClick={() => setDisplay((current) => ({ ...current, [key]: !current[key] }))}>{text}</button>)}
            </div>
            <div className="fav-display-title">悬停按键</div>
            <div className="fav-icon-toggles">
              {HOVER_KEYS.map(([key, text, icon]) => {
                const on = display.hover.includes(key);
                return <button key={key} type="button" className={on ? "is-on" : ""} aria-pressed={on}
                  aria-label={text} title={`${text}（${on ? "显示" : "隐藏"}）`}
                  onClick={() => setDisplay((current) => ({
                    ...current,
                    hover: HOVER_KEYS.map(([item]) => item).filter((item) => item === key ? !on : current.hover.includes(item))
                  }))}>
                  <NextIcon name={icon} />
                </button>;
              })}
            </div>
          </div>}
          {menu === "add" && <div className="next-menu fav-menu" role="menu">
            {ADD_GROUPS.map((group, index) => <div key={index} className="fav-menu-group">
              {index > 0 && <hr />}
              {group.map(([text, icon, muted]) => <button key={text} type="button" role="menuitem"
                className={muted ? "is-muted" : ""} onClick={() => { setMenu(null); if (icon === "text") setAddingText(true); }}>
                <NextIcon name={icon} /><span>{text}</span>
              </button>)}
            </div>)}
          </div>}
          {menu === "sort" && <div className="next-menu fav-menu" role="menu">
            {menuItems.map((item) => <button key={item.text} type="button" role="menuitemradio"
              aria-checked={item.checked}
              onClick={() => { item.run(); setMenu(null); }}>
              <span className="fav-check">{item.checked ? "●" : ""}</span><span>{item.text}</span>
            </button>)}
          </div>}
        </footer>
      </div>
      {actions.overlays}
      {addingText && <GpuiFavoriteTextEditor heading="添加文本收藏" initialFolder={scopeId}
        onClose={() => setAddingText(false)} onSaved={(id, target) => {
          setAddingText(false); setFolder(target); setSelected(id); setQuery(""); setType("all");
          const branch = folderBranch(items, target);
          if (tree) setExpanded((current) => new Set([...current, ...branch]));
          if (hasSidebar) setSideExpanded((current) => new Set([...current, ...branch]));
        }} />}
    </section>
  );
}
