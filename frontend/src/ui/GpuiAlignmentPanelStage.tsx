import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import tokens from "../../../ui-design/clip-main.tokens.json";
import { NextIcon, OverlayScrollArea, type NextIconName } from "./GpuiAlignmentNextStage";
import "./GpuiAlignmentPanelStage.css";

export type PanelPreviewState = "ready" | "empty" | "loading" | "error";
export type GpuiAlignmentPanelStageProps = {
  previewState?: PanelPreviewState;
  stress?: boolean;
};

type Kind = "folder" | "text" | "code" | "link" | "file" | "image";
type PanelNode = { id: string; name: string; kind: Kind; children?: PanelNode[] };

// Invented fixtures only. This stage never connects to a host or reads the
// user's clipboard, favorites, files or window settings.
const SAMPLE: PanelNode = {
  id: "root", name: "收藏夹", kind: "folder", children: [
    { id: "common", name: "常用", kind: "folder", children: [
      { id: "common-work", name: "工作资料", kind: "folder", children: [
        { id: "work-notes", name: "会议记录模板", kind: "text" },
        { id: "work-link", name: "协作文档", kind: "link" },
        { id: "work-file", name: "项目说明.pdf", kind: "file" }
      ] },
      { id: "common-sign", name: "邮件签名", kind: "text" },
      { id: "common-address", name: "示例收货地址", kind: "text" },
      { id: "common-search", name: "文档搜索", kind: "link" },
      { id: "common-script", name: "开发环境检查", kind: "code" },
      { id: "common-image", name: "配色参考.png", kind: "image" }
    ] },
    { id: "references", name: "设计参考", kind: "folder", children: [
      { id: "reference-icons", name: "图标规范", kind: "link" },
      { id: "reference-image", name: "界面草图.png", kind: "image" },
      { id: "reference-file", name: "设计说明.pdf", kind: "file" }
    ] },
    { id: "reply", name: "常用回复", kind: "text" },
    { id: "signature", name: "邮件签名", kind: "text" },
    { id: "docs", name: "项目文档", kind: "link" },
    { id: "command", name: "开发启动命令", kind: "code" },
    { id: "meeting", name: "会议记录模板", kind: "text" },
    { id: "address", name: "示例收货地址", kind: "text" },
    { id: "snippet", name: "日期格式片段", kind: "code" },
    { id: "manual", name: "使用说明.pdf", kind: "file" },
    { id: "palette", name: "配色参考.png", kind: "image" },
    { id: "resources", name: "常用资源", kind: "link" },
    { id: "checklist", name: "发布检查清单", kind: "text" }
  ]
};

const KIND_ICON: Record<Kind, NextIconName> = {
  folder: "folder-closed", text: "text", code: "code", link: "link", file: "file", image: "image"
};
const ADD_GROUPS: readonly (readonly [string, NextIconName][])[] = [
  [["从剪贴板收藏", "clipboard"], ["添加文本", "text"]],
  [["添加文件", "file"], ["添加文件夹", "folder-open"], ["添加当前打开网址", "link"]],
  [["新建收藏夹", "folder-closed"]]
];

function findFolder(root: PanelNode, id: string): PanelNode | undefined {
  if (root.id === id) return root;
  for (const node of root.children ?? []) {
    if (node.kind !== "folder") continue;
    const found = findFolder(node, id);
    if (found) return found;
  }
  return undefined;
}

function findParent(root: PanelNode, id: string): PanelNode | undefined {
  for (const node of root.children ?? []) {
    if (node.id === id) return root;
    if (node.kind !== "folder") continue;
    const found = findParent(node, id);
    if (found) return found;
  }
  return undefined;
}

function buildSample(stress: boolean): PanelNode {
  if (!stress) return SAMPLE;
  const leaves = SAMPLE.children!.filter((node) => node.kind !== "folder");
  const extra = Array.from({ length: 1000 - SAMPLE.children!.length }, (_, index) => ({
    ...leaves[index % leaves.length], id: `stress-${index}`
  }));
  return { ...SAMPLE, children: [...SAMPLE.children!, ...extra] };
}

/** Detached favorites panel proposal, using the main favorites chrome tokens. */
export function GpuiAlignmentPanelStage({ previewState = "ready", stress = false }: GpuiAlignmentPanelStageProps): JSX.Element {
  const sample = useMemo(() => buildSample(stress), [stress]);
  const [folderId, setFolderId] = useState("root");
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState("reply");
  const [sidebar, setSidebar] = useState(false);
  const [expanded, setExpanded] = useState<Set<string>>(() => new Set(["root"]));
  const [adding, setAdding] = useState(false);
  const [pinned, setPinned] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const refreshTimer = useRef<number>();
  const addButton = useRef<HTMLButtonElement>(null);
  const addMenu = useRef<HTMLDivElement>(null);
  const scope = findFolder(sample, folderId) ?? sample;
  const parent = findParent(sample, scope.id);
  const normalized = query.normalize("NFKC").trim().toLowerCase();
  const rows = previewState === "ready" ? (scope.children ?? []).filter((node) =>
    !normalized || node.name.normalize("NFKC").toLowerCase().includes(normalized)) : [];
  const activeId = rows.some((node) => node.id === selected) ? selected : rows[0]?.id;

  useEffect(() => () => window.clearTimeout(refreshTimer.current), []);
  useEffect(() => {
    if (adding) addMenu.current?.querySelector<HTMLButtonElement>("[role=menuitem]")?.focus();
  }, [adding]);

  const closeMenu = () => {
    setAdding(false);
    addButton.current?.focus();
  };

  const navigate = (node: PanelNode) => {
    setFolderId(node.id);
    setQuery("");
    setSelected("");
    setAdding(false);
  };

  const toggleFolder = (node: PanelNode) => {
    if (!node.children?.some((child) => child.kind === "folder")) { navigate(node); return; }
    setExpanded((current) => {
      const next = new Set(current);
      if (next.has(node.id)) next.delete(node.id); else next.add(node.id);
      return next;
    });
  };

  const directory = (node: PanelNode, depth: number): JSX.Element[] => {
    const open = expanded.has(node.id);
    const hasFolders = node.children?.some((child) => child.kind === "folder") ?? false;
    return [
      <div key={node.id} className={`panel-directory${scope.id === node.id ? " is-active" : ""}`}
        style={{ paddingLeft: depth * tokens.layout.searchIconInset }}>
        <button type="button" className="panel-directory-icon" title={hasFolders ? `${open ? "收起" : "展开"}${node.name}` : node.name}
          aria-label={hasFolders ? `${open ? "收起" : "展开"}${node.name}` : node.name}
          aria-expanded={hasFolders ? open : undefined} onClick={() => toggleFolder(node)}>
          <NextIcon name={hasFolders && open ? "folder-open" : "folder-closed"} />
        </button>
        <button type="button" className="panel-directory-name" title={node.name} aria-current={scope.id === node.id ? "page" : undefined}
          onClick={() => navigate(node)}>{node.name}</button>
      </div>,
      ...(open ? (node.children ?? []).filter((child) => child.kind === "folder").flatMap((child) => directory(child, depth + 1)) : [])
    ];
  };

  const chooseRow = (node: PanelNode) => {
    if (node.kind === "folder") navigate(node); else setSelected(node.id);
  };
  const listKey = (event: KeyboardEvent<HTMLUListElement>) => {
    const index = rows.findIndex((node) => node.id === activeId);
    if (index < 0) return;
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      chooseRow(rows[index]);
      return;
    }
    const next = event.key === "ArrowDown" ? Math.min(rows.length - 1, index + 1)
      : event.key === "ArrowUp" ? Math.max(0, index - 1)
      : event.key === "Home" ? 0 : event.key === "End" ? rows.length - 1 : -1;
    if (next < 0) return;
    event.preventDefault();
    setSelected(rows[next].id);
    event.currentTarget.querySelectorAll<HTMLElement>("[role=option]")[next]?.scrollIntoView({ block: "nearest" });
  };
  const menuKey = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === "Tab") { closeMenu(); return; }
    const items = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>("[role=menuitem]"));
    const index = items.indexOf(document.activeElement as HTMLButtonElement);
    const next = event.key === "ArrowDown" ? (index + 1) % items.length
      : event.key === "ArrowUp" ? (index - 1 + items.length) % items.length
      : event.key === "Home" ? 0 : event.key === "End" ? items.length - 1 : -1;
    if (next < 0) return;
    event.preventDefault();
    items[next]?.focus();
  };

  const emptyText = previewState === "loading" ? "正在加载收藏…"
    : previewState === "error" ? "收藏加载失败，请刷新重试"
    : normalized ? "没有匹配的收藏" : "这个收藏夹还是空的";

  return (
    <section className="gpui-align-stage next-stage panel-stage" data-gpui-alignment-stage aria-label="独立收藏面板设计舞台"
      onKeyDown={(event) => { if (event.key === "Escape" && adding) { event.preventDefault(); closeMenu(); } }}>
      <header className="next-titlebar panel-titlebar">
        <span className="panel-title-icon"><NextIcon name="folder-open" /></span>
        <span className="panel-title" title={scope.name}>{scope.name}</span>
        <span className="gpui-align-title-drag" />
        <div className="next-window-actions">
          <button type="button" className={pinned ? "is-on" : ""} aria-pressed={pinned}
            aria-label={pinned ? "取消固定面板" : "固定面板"} title={pinned ? "取消固定面板" : "固定面板"}
            onClick={() => setPinned((current) => !current)}><NextIcon name="pin" /></button>
          <button type="button" aria-label="设置" title="面板设置"><NextIcon name="gear" /></button>
          <button type="button" aria-label="关闭" title="关闭面板"><NextIcon name="close" /></button>
        </div>
      </header>

      <div className="gpui-align-content next-content">
        <div className="next-toolbar panel-toolbar">
          <button type="button" className="panel-back" disabled={!parent} aria-label="返回上级目录"
            title={parent ? `返回${parent.name}` : "已在根目录"} onClick={() => { if (parent) navigate(parent); }}>
            <NextIcon name="chevron-left" />
          </button>
          <label className="next-search panel-search">
            <NextIcon name="search" />
            <input aria-label="搜索当前目录" placeholder="搜索当前目录" value={query} onChange={(event) => setQuery(event.target.value)} />
          </label>
        </div>

        <div className="panel-body">
          {sidebar && <nav className="panel-sidebar" aria-label="收藏目录">{directory(sample, 0)}</nav>}
          <OverlayScrollArea>
            <ul className="gpui-align-list panel-list" role="listbox" aria-label={`${scope.name}的内容`}
              tabIndex={0} aria-activedescendant={activeId ? `panel-row-${activeId}` : undefined}
              aria-busy={previewState === "loading" || refreshing} onKeyDown={listKey}>
              {rows.map((node) => <li key={node.id} id={`panel-row-${node.id}`} role="option" aria-selected={activeId === node.id}
                className={`panel-row${node.kind === "folder" ? " is-folder" : ""}${activeId === node.id ? " is-selected" : ""}`}
                title={node.kind === "folder" ? `${node.name} · ${node.children?.length ?? 0} 项` : node.name}
                onClick={() => chooseRow(node)}>
                <span className="panel-kind"><NextIcon name={KIND_ICON[node.kind]} /></span>
                <span className="panel-row-name">{node.name}</span>
                {node.kind === "folder" && <span className="panel-row-meta"><span>{node.children?.length ?? 0}</span><NextIcon name="chevron-right" size={tokens.layout.pinMarkSize} /></span>}
              </li>)}
              {rows.length === 0 && <li className={`gpui-align-empty${previewState === "error" ? " is-error" : ""}`} role="presentation">{emptyText}</li>}
            </ul>
          </OverlayScrollArea>
        </div>

        {adding && <div className="panel-menu-backdrop" onClick={closeMenu} />}
        <footer className="next-footer panel-footer">
          <button type="button" className={sidebar ? "is-on" : ""} aria-pressed={sidebar}
            aria-label={sidebar ? "隐藏目录栏" : "显示目录栏"} title={sidebar ? "隐藏目录栏" : "显示目录栏"}
            onClick={() => setSidebar((current) => !current)}><NextIcon name="layout-sidebar" /></button>
          <span className="panel-count">{previewState === "loading" ? "加载中…" : `${rows.length} 项`}</span>
          <span className="gpui-align-footer-spacer" />
          <button ref={addButton} type="button" className={adding ? "is-open" : ""} aria-label="添加" title="添加" aria-haspopup="menu"
            aria-expanded={adding} onClick={() => setAdding((current) => !current)}><NextIcon name="plus" /></button>
          <button type="button" className={refreshing ? "is-refreshing" : ""} aria-label="刷新" title="刷新"
            onClick={() => {
              setAdding(false);
              setRefreshing(true);
              window.clearTimeout(refreshTimer.current);
              refreshTimer.current = window.setTimeout(() => setRefreshing(false), tokens.scrollbar.fadeOutMs);
            }}><NextIcon name="refresh" /></button>
          {adding && <div ref={addMenu} className="next-menu panel-menu" role="menu" aria-label="添加收藏" onKeyDown={menuKey}>
            {ADD_GROUPS.map((group, index) => <div key={index} className="panel-menu-group">
              {index > 0 && <hr />}
              {group.map(([name, icon]) => <button key={name} type="button" role="menuitem" tabIndex={-1} onClick={closeMenu}>
                <NextIcon name={icon} /><span>{name}</span>
              </button>)}
            </div>)}
          </div>}
        </footer>
      </div>
    </section>
  );
}
