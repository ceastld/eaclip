import { useState, type CSSProperties } from "react";
import tokens from "../../../ui-design/clip-main.tokens.json";
import { NextIcon, type NextIconName } from "./GpuiAlignmentNextStage";
import "./GpuiAlignmentUnifiedSettingsStage.css";

// Unified settings design shared by GPUI and Legacy WPF. Fixed samples only; no host connection or writes.
type Row = { id: string; title: string; description?: string } & (
  | { kind: "choice"; value: string; options: string[] }
  | { kind: "toggle"; value: boolean }
  | { kind: "number"; value: number });
type Group = { title: string; rows: Row[] };
type Section = { id: string; label: string; groups: Group[] };
type Page = { id: string; label: string; icon: NextIconName; sections: Section[] };

const choice = (id: string, title: string, description: string, value: string, options: string[]): Row =>
  ({ id, title, description, kind: "choice", value, options });

const PAGES: Page[] = [
  { id: "capture", label: "采集", icon: "clipboard", sections: [
    { id: "types", label: "内容类型", groups: [{ title: "内容类型", rows: [
      choice("text", "文字与链接", "自动记录复制的文字和网页链接。", "自动记录", ["自动记录", "不记录"]),
      choice("html", "富文本", "保留文字格式，列表预览只显示文字。", "保留原格式", ["保留原格式", "仅文字", "不记录"]),
      choice("image", "图片", "保存 PNG 与位图内容；单条上限 8 MiB。", "自动记录", ["自动记录", "不记录"]),
      choice("file", "文件与文件夹", "仅记录路径引用，文件移动或删除后可能无法输出。", "保存文件引用", ["保存文件引用", "不记录"])
    ] }] },
    { id: "apps", label: "应用过滤", groups: [{ title: "应用过滤", rows: [
      { id: "ignoreApps", title: "忽略的应用", description: "来自这些进程的复制不会进入历史。", kind: "choice", value: "3 个应用", options: ["3 个应用"] },
      { id: "ignorePasswords", title: "跳过密码管理器", description: "识别常见密码管理器写入的内容并跳过。", kind: "toggle", value: true }
    ] }] },
    { id: "sensitive", label: "敏感内容", groups: [{ title: "敏感内容", rows: [
      { id: "mask", title: "遮挡疑似密码", description: "模糊遮挡剪贴板、收藏及其内容预览中的疑似密码和密钥。", kind: "toggle", value: false },
      { id: "expire", title: "自动删除（分钟）", description: "敏感条目在此时间后从历史删除；0 表示不删除。", kind: "number", value: 10 }
    ] }] }
  ] },
  { id: "history", label: "历史", icon: "refresh", sections: [
    { id: "keep", label: "保留", groups: [{ title: "保留", rows: [
      { id: "limit", title: "历史条数上限", description: "超出后删除最早的未置顶条目。", kind: "number", value: 500 },
      { id: "dedupe", title: "合并重复内容", description: "再次复制相同内容时移到顶部，不新增条目。", kind: "toggle", value: true }
    ] }] }
  ] },
  { id: "actions", label: "操作", icon: "copy", sections: [] },
  { id: "appearance", label: "界面", icon: "layout-sidebar", sections: [
    { id: "theme", label: "主题", groups: [{ title: "外观", rows: [
      choice("themeMode", "界面主题", "跟随系统，或固定浅色、深色。", "跟随系统", ["跟随系统", "浅色", "深色", "自定义"]),
      choice("density", "列表间距", "同时作用于行内留白与条目间距。", "中", ["小", "中", "大"])
    ] }] }
  ] },
  { id: "hotkeys", label: "快捷键", icon: "keyboard", sections: [] },
  { id: "data", label: "数据", icon: "folder-open", sections: [] },
  { id: "about", label: "关于", icon: "more", sections: [] }
];

const geometry = tokens.unifiedSettings;
const stageStyle = Object.fromEntries(Object.entries(geometry).map(([key, value]) => [
  `--us-${key}`, key.endsWith("Ms") ? `${value}ms` : key.endsWith("Percent") ? `${value}%` : key === "lineHeight" ? `${value}` : `${value}px`
])) as CSSProperties;

export function GpuiAlignmentUnifiedSettingsStage(): JSX.Element {
  const [pageId, setPageId] = useState("capture");
  const [sectionId, setSectionId] = useState("types");
  const [query, setQuery] = useState("");
  const [values, setValues] = useState<Record<string, string | boolean | number>>({});
  const page = PAGES.find((item) => item.id === pageId) ?? PAGES[0];
  const section = page.sections.find((item) => item.id === sectionId) ?? page.sections[0];
  const value = (row: Row) => values[row.id] ?? row.value;
  const set = (id: string, next: string | boolean | number) => setValues((current) => ({ ...current, [id]: next }));
  const openPage = (next: Page) => { setPageId(next.id); setSectionId(next.sections[0]?.id ?? ""); };

  const control = (row: Row) => {
    if (row.kind === "toggle") return <button type="button" role="switch" aria-checked={Boolean(value(row))} aria-label={row.title}
      className={`us-switch${value(row) ? " is-on" : ""}`} onClick={() => set(row.id, !value(row))}><span /></button>;
    if (row.kind === "number") return <input className="us-number" type="number" aria-label={row.title} value={Number(value(row))}
      onChange={(event) => set(row.id, Number(event.target.value))} />;
    const options = row.options;
    return <button type="button" className="us-value" aria-label={`${row.title}：${value(row)}`}
      onClick={() => set(row.id, options[(options.indexOf(String(value(row))) + 1) % options.length])}>{String(value(row))}</button>;
  };

  return <section className="gpui-align-stage us-stage" style={stageStyle} data-gpui-alignment-stage aria-label="统一设置设计">
    <aside className="us-sidebar">
      <div className="us-brand">
        <span className="us-brand-icon"><NextIcon name="clipboard" size={18} /></span>
        <div><strong>剪贴板</strong><small>设置 · v0.8.321</small></div>
      </div>
      <nav aria-label="设置分类">
        {PAGES.map((item) => <button key={item.id} type="button" className={`us-nav${item.id === page.id ? " is-active" : ""}`}
          aria-current={item.id === page.id ? "page" : undefined} onClick={() => openPage(item)}>
          <NextIcon name={item.icon} size={geometry.navIconSize} /><span>{item.label}</span>
        </button>)}
      </nav>
      <div className="us-storage">
        <small>本地存储</small>
        <strong>1,284 条记录</strong>
        <span className="us-storage-bar"><span style={{ width: "36%" }} /></span>
        <small>46.2 / 128 MB · 内容容量</small>
      </div>
    </aside>
    <main className="us-panel">
      <header className="us-header">
        <h1>{page.label}</h1>
        <label className="us-search">
          <NextIcon name="search" size={16} />
          <input value={query} placeholder="搜索设置" aria-label="搜索设置" onChange={(event) => setQuery(event.target.value)} />
          {query ? <button type="button" aria-label="清除搜索" onClick={() => setQuery("")}><NextIcon name="close" size={12} /></button>
            : <kbd>Ctrl F</kbd>}
        </label>
      </header>
      {page.sections.length > 1 && <div className="us-tabs" role="tablist">
        {page.sections.map((item) => <button key={item.id} type="button" role="tab" aria-selected={item.id === section?.id}
          className={item.id === section?.id ? "is-active" : ""} onClick={() => setSectionId(item.id)}>{item.label}</button>)}
      </div>}
      <div className="us-body">
        {!section && <p className="us-empty">此分类仅展示导航样例。</p>}
        {section?.groups.map((group) => <section key={group.title} className="us-group">
          <header><span>{group.title}</span><small>{group.rows.length} 项</small></header>
          <div className="us-card">{group.rows.map((row) => <div key={row.id} className="us-row">
            <div><div className="us-row-title">{row.title}</div>{row.description && <div className="us-row-description">{row.description}</div>}</div>
            {control(row)}
          </div>)}</div>
        </section>)}
      </div>
      <footer className="us-footer">
        <span>开关与选项自动保存；输入内容请点保存</span>
        <button type="button" className="us-primary">完成</button>
      </footer>
    </main>
  </section>;
}
