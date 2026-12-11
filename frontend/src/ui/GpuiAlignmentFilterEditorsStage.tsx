import { useEffect, useMemo, useRef, useState, type ReactNode, type UIEvent } from "react";
import "./GpuiAlignmentFilterEditorsStage.css";

// 2026-10-24 proposal: filter editors anchored to the category row "⋯".
// Both share one popover shell: fixed header, scrolling body, fixed footer,
// so Save / Cancel never scroll out of reach (category editor complaint).
type Popover = "process-add" | "process-edit" | "categories";
type Source = { exe: string; name: string; count: number; seen: string; hue: number; glyph: string };

const SOURCES: Source[] = [
  { exe: "chrome.exe", name: "Google Chrome", count: 1284, seen: "刚刚", hue: 210, glyph: "C" },
  { exe: "WeChat.exe", name: "微信", count: 932, seen: "3 分钟前", hue: 130, glyph: "微" },
  { exe: "Code.exe", name: "Visual Studio Code", count: 611, seen: "12 分钟前", hue: 205, glyph: "<>" },
  { exe: "WXWork.exe", name: "企业微信", count: 402, seen: "今天 09:41", hue: 200, glyph: "企" },
  { exe: "explorer.exe", name: "文件资源管理器", count: 388, seen: "今天 09:12", hue: 45, glyph: "□" },
  { exe: "QQ.exe", name: "QQ", count: 251, seen: "昨天", hue: 195, glyph: "Q" },
  { exe: "WindowsTerminal.exe", name: "Windows Terminal", count: 197, seen: "昨天", hue: 0, glyph: ">_" },
  { exe: "msedge.exe", name: "Microsoft Edge", count: 143, seen: "10-21", hue: 175, glyph: "e" },
  { exe: "EXCEL.EXE", name: "Excel", count: 96, seen: "10-20", hue: 145, glyph: "X" },
  { exe: "Snipaste.exe", name: "Snipaste", count: 71, seen: "10-18", hue: 30, glyph: "S" },
  { exe: "Obsidian.exe", name: "Obsidian", count: 38, seen: "10-11", hue: 265, glyph: "O" },
  { exe: "Feishu.exe", name: "飞书", count: 12, seen: "09-30", hue: 220, glyph: "飞" }
];

type TypeKey = "all" | "text" | "plaintext" | "richtext" | "image" | "file" | "url" | "other";
const TYPES: { key: TypeKey; label: string }[] = [
  { key: "all", label: "全部" }, { key: "text", label: "所有文本" }, { key: "plaintext", label: "纯文本" },
  { key: "richtext", label: "富文本" }, { key: "image", label: "图片" }, { key: "file", label: "文件" },
  { key: "url", label: "网址" }, { key: "other", label: "步骤" }
];
const AUTO_NAME: Record<TypeKey, string> = {
  all: "默认", text: "文本", plaintext: "纯文本", richtext: "富文本", image: "图片", file: "文件", url: "网址", other: "步骤"
};
type Row = { id: number; name: string; type: TypeKey };
let nextRowId = 100;
const DEFAULT_ROWS: Row[] = [
  { id: 1, name: "", type: "all" }, { id: 2, name: "", type: "text" }, { id: 3, name: "", type: "richtext" },
  { id: 4, name: "", type: "image" }, { id: 5, name: "", type: "file" }, { id: 6, name: "", type: "url" }
];
const SAVED_ROWS: Row[] = [
  ...DEFAULT_ROWS.slice(0, 4),
  { id: 7, name: "截图", type: "image" },
  ...DEFAULT_ROWS.slice(4),
  { id: 8, name: "代码片段", type: "plaintext" },
  { id: 9, name: "", type: "other" }
];
const rowLabel = (row: Row) => row.name.trim() || AUTO_NAME[row.type];
const sameRows = (a: Row[], b: Row[]) => a.length === b.length && a.every((row, index) => row.id === b[index].id && row.name === b[index].name && row.type === b[index].type);

function Icon({ name, size = 16 }: { name: string; size?: number }): JSX.Element {
  const paths: Record<string, ReactNode> = {
    close: <path d="M4.5 4.5l7 7m0-7l-7 7" />,
    search: <><circle cx="7" cy="7" r="4.5" /><path d="M10.5 10.5L14 14" /></>,
    check: <path d="M3.5 8.5l3 3 6-7" />,
    grip: <><circle cx="6" cy="4" r=".8" /><circle cx="10" cy="4" r=".8" /><circle cx="6" cy="8" r=".8" /><circle cx="10" cy="8" r=".8" /><circle cx="6" cy="12" r=".8" /><circle cx="10" cy="12" r=".8" /></>,
    more: <><circle cx="3.5" cy="8" r=".9" /><circle cx="8" cy="8" r=".9" /><circle cx="12.5" cy="8" r=".9" /></>,
    plus: <path d="M8 3.5v9M3.5 8h9" />,
    info: <><circle cx="8" cy="8" r="6" /><path d="M8 7.2V11M8 5v.2" /></>,
    foreground: <><rect x="2" y="3" width="12" height="9" rx="1.5" /><path d="M2 5.5h12M6 14h4" /></>,
    all: <><rect x="2.5" y="2.5" width="4.5" height="4.5" rx="1" /><rect x="9" y="2.5" width="4.5" height="4.5" rx="1" /><rect x="2.5" y="9" width="4.5" height="4.5" rx="1" /><rect x="9" y="9" width="4.5" height="4.5" rx="1" /></>,
    pin: <path d="M6 2.5h4l-.7 4 2.2 2H4.5l2.2-2zM8 8.5V14" />,
    pause: <path d="M6 4v8M10 4v8" />,
    gear: <><circle cx="8" cy="8" r="2.2" /><path d="M8 1.8v1.7M8 12.5v1.7M1.8 8h1.7M12.5 8h1.7M3.6 3.6l1.2 1.2M11.2 11.2l1.2 1.2M3.6 12.4l1.2-1.2M11.2 4.8l1.2-1.2" /></>,
    chevron: <path d="M5 6.5l3 3 3-3" />,
    trash: <path d="M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.6 8.5h5.8l.6-8.5" />
  };
  return <svg className="fe-icon" width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor"
    strokeWidth="1.2" strokeLinecap="round" strokeLinejoin="round" aria-hidden>{paths[name]}</svg>;
}

function AppIcon({ source, size = 20 }: { source: Source; size?: number }): JSX.Element {
  return <span className="fe-app-icon" style={{ width: size, height: size, fontSize: size * (source.glyph.length > 1 ? 0.4 : 0.52),
    background: `linear-gradient(140deg, hsl(${source.hue} 70% 58%), hsl(${(source.hue + 25) % 360} 62% 44%))` }}>{source.glyph}</span>;
}

/** Scroll edges: header/footer get a hairline shadow only while content hides behind them. */
function useScrollEdges(): [(event: UIEvent<HTMLDivElement>) => void, { top: boolean; bottom: boolean }, React.RefObject<HTMLDivElement>] {
  const [edges, setEdges] = useState({ top: false, bottom: false });
  const node = useRef<HTMLDivElement>(null);
  const measure = (el: HTMLDivElement) => {
    const top = el.scrollTop > 1;
    const bottom = el.scrollTop + el.clientHeight < el.scrollHeight - 1;
    setEdges((prev) => prev.top === top && prev.bottom === bottom ? prev : { top, bottom });
  };
  useEffect(() => {
    if (!node.current) return;
    const el = node.current;
    measure(el);
    const observer = new ResizeObserver(() => measure(el));
    observer.observe(el);
    if (el.firstElementChild) observer.observe(el.firstElementChild);
    return () => observer.disconnect();
  }, []);
  return [(event) => measure(event.currentTarget), edges, node];
}

function ProcessFilterPopover({ mode, onClose }: { mode: "add" | "edit"; onClose: () => void }): JSX.Element {
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState<string[]>(mode === "edit" ? ["chrome.exe", "WeChat.exe"] : []);
  const [foreground, setForeground] = useState(false);
  const [name, setName] = useState("");
  const [onScroll, edges, bodyRef] = useScrollEdges();
  const matches = SOURCES.filter((source) => {
    const q = query.trim().toLowerCase();
    return !q || source.name.toLowerCase().includes(q) || source.exe.toLowerCase().includes(q);
  });
  const chosen = SOURCES.filter((source) => selected.includes(source.exe));
  const autoName = [...chosen.slice(0, 2).map((s) => s.name.replace(/^(Google|Microsoft|Visual Studio) /, "")), ...(foreground ? ["前台"] : [])]
    .join(" · ") + (chosen.length > 2 ? ` 等 ${chosen.length} 个` : "");
  const count = chosen.length + (foreground ? 1 : 0);
  const toggle = (exe: string) => setSelected((list) => list.includes(exe) ? list.filter((item) => item !== exe) : [...list, exe]);
  return (
    <div className="fe-popover" role="dialog" aria-label={mode === "add" ? "添加进程筛选" : "编辑进程筛选"}>
      <header className={edges.top ? "is-raised" : ""}>
        <div className="fe-head">
          <b>{mode === "add" ? "添加进程筛选" : "编辑进程筛选"}</b>
          <span>{count > 0 ? `已选 ${count} 项` : "只看指定软件复制的内容"}</span>
          <button className="fe-icon-btn" onClick={onClose} title="关闭 (Esc)"><Icon name="close" /></button>
        </div>
        <label className="fe-search">
          <Icon name="search" size={14} />
          <input value={query} onChange={(event) => setQuery(event.target.value)} placeholder="搜索软件名或进程名" />
          {query && <button className="fe-icon-btn is-small" onClick={() => setQuery("")}><Icon name="close" size={12} /></button>}
        </label>
      </header>
      <div className="fe-body" ref={bodyRef} onScroll={onScroll}>
        <div>
          {!query && <>
            <button className={`fe-source${foreground ? " is-selected" : ""}`} onClick={() => setForeground((value) => !value)}>
              <span className="fe-special-icon"><Icon name="foreground" size={14} /></span>
              <span className="fe-source-text"><b>当前前台软件</b><small>切到哪个软件，就只看它复制的内容</small></span>
              <span className="fe-check">{foreground && <Icon name="check" size={12} />}</span>
            </button>
            <div className="fe-group-label">复制来源 · 最近使用在前</div>
          </>}
          {matches.map((source) => {
            const on = selected.includes(source.exe);
            return (
              <button key={source.exe} className={`fe-source${on ? " is-selected" : ""}`} onClick={() => toggle(source.exe)} title={source.exe}>
                <AppIcon source={source} />
                <span className="fe-source-text"><b>{source.name}</b><small>{source.exe} · {source.count.toLocaleString()} 条 · {source.seen}</small></span>
                <span className="fe-check">{on && <Icon name="check" size={12} />}</span>
              </button>
            );
          })}
          {matches.length === 0 && <div className="fe-empty">没有匹配「{query}」的软件<small>只列出复制过内容的软件</small></div>}
        </div>
      </div>
      <footer className={edges.bottom ? "is-raised" : ""}>
        <div className="fe-result">
          <span>标签名</span>
          <div className="fe-name">
            {chosen[0] && <AppIcon source={chosen[0]} size={14} />}
            {!chosen[0] && foreground && <span className="fe-special-icon is-tiny"><Icon name="foreground" size={11} /></span>}
            <input value={name} onChange={(event) => setName(event.target.value)} placeholder={autoName || "先选择软件"} disabled={count === 0} />
            {!name && count > 0 && <em>自动</em>}
          </div>
        </div>
        <div className="fe-actions">
          {mode === "edit" && <button className="fe-btn is-danger" title="删除这个进程筛选标签"><Icon name="trash" size={14} />删除</button>}
          <span className="fe-spacer" />
          <button className="fe-btn" onClick={onClose}>取消</button>
          <button className="fe-btn is-primary" disabled={count === 0}>{mode === "add" ? "添加并启用" : "保存"}</button>
        </div>
      </footer>
    </div>
  );
}

function CategoryPopover({ onClose, width }: { onClose: () => void; width: number }): JSX.Element {
  const [baseline, setBaseline] = useState<Row[]>(SAVED_ROWS);
  const [rows, setRows] = useState<Row[]>(SAVED_ROWS);
  const [undo, setUndo] = useState<{ label: string; rows: Row[] } | null>(null);
  const [menu, setMenu] = useState<number | null>(null);
  const [savedFlash, setSavedFlash] = useState(false);
  const [preview, setPreview] = useState(1);
  const [onScroll, edges, bodyRef] = useScrollEdges();
  const dirty = !sameRows(rows, baseline);
  const update = (id: number, patch: Partial<Row>) => setRows((list) => list.map((row) => row.id === id ? { ...row, ...patch } : row));
  const remove = (row: Row) => { setUndo({ label: `已移除「${rowLabel(row)}」`, rows }); setRows((list) => list.filter((item) => item.id !== row.id)); setMenu(null); };
  const move = (index: number, delta: number) => setRows((list) => {
    const next = [...list]; const [row] = next.splice(index, 1); next.splice(index + delta, 0, row); return next;
  });
  // Preview strip shows what fits; the rest collapse into its own "⋯" like the real bar.
  const fit = useMemo(() => {
    let used = 34; let shown = 0;
    for (const row of rows) { const w = row.type === "all" && !row.name ? 30 : 20 + rowLabel(row).length * 12; if (used + w > width - 32) break; used += w + 3; shown += 1; }
    return shown;
  }, [rows, width]);
  return (
    <div className="fe-popover" role="dialog" aria-label="自定义分类" onClick={() => setMenu(null)}>
      <header className={edges.top ? "is-raised" : ""}>
        <div className="fe-head">
          <b>自定义分类</b>
          <span className="fe-help" title="可增删、改名、改类型与排序；置顶分栏由「单独分栏显示置顶项」控制。更改分类只改变筛选栏，不修改剪贴板内容。"><Icon name="info" size={13} /></span>
          <button className="fe-icon-btn" onClick={onClose} title="关闭 (Esc)"><Icon name="close" /></button>
        </div>
        <div className="fe-preview" aria-label="分类栏预览">
          {rows.slice(0, fit).map((row) => (
            <button key={row.id} className={`fe-chip${preview === row.id ? " is-active" : ""}${row.type === "all" && !row.name ? " is-icon" : ""}`}
              onClick={() => setPreview(row.id)} title={rowLabel(row)}>
              {row.type === "all" && !row.name ? <Icon name="all" size={14} /> : rowLabel(row)}
            </button>
          ))}
          {fit < rows.length && <span className="fe-chip is-icon is-more" title={`还有 ${rows.length - fit} 个收在「⋯」`}><Icon name="more" size={14} /></span>}
        </div>
      </header>
      <div className="fe-body" ref={bodyRef} onScroll={onScroll}>
        <div>
          <div className="fe-col-labels"><span /><span>名称（留空自动）</span><span>内容类型</span><span /></div>
          {rows.map((row, index) => (
            <div key={row.id} className="fe-cat-row">
              <span className="fe-grip" title="拖动排序"><Icon name="grip" size={14} /></span>
              <label className="fe-cat-name">
                <input value={row.name} placeholder={AUTO_NAME[row.type]} onChange={(event) => update(row.id, { name: event.target.value })} />
              </label>
              <label className="fe-select">
                <select value={row.type} onChange={(event) => update(row.id, { type: event.target.value as TypeKey })}>
                  {TYPES.map((type) => <option key={type.key} value={type.key}>{type.label}</option>)}
                </select>
                <Icon name="chevron" size={12} />
              </label>
              <span className="fe-row-more">
                <button className="fe-icon-btn" onClick={(event) => { event.stopPropagation(); setMenu(menu === row.id ? null : row.id); }} title="更多操作"><Icon name="more" size={14} /></button>
                {menu === row.id && <div className="fe-menu" onClick={(event) => event.stopPropagation()}>
                  <button disabled={index === 0} onClick={() => { move(index, -1); setMenu(null); }}>上移</button>
                  <button disabled={index === rows.length - 1} onClick={() => { move(index, 1); setMenu(null); }}>下移</button>
                  <hr />
                  <button className="is-danger" disabled={rows.length <= 1} onClick={() => remove(row)}>移除分类<small>保留剪贴板内容</small></button>
                </div>}
              </span>
            </div>
          ))}
          <button className="fe-add-row" onClick={() => { setRows((list) => [...list, { id: nextRowId++, name: "", type: "all" }]); setUndo(null); }}>
            <Icon name="plus" size={14} />添加分类
          </button>
        </div>
      </div>
      {undo && <div className="fe-notice">
        <span>{undo.label}，保存后生效</span>
        <button onClick={() => { setRows(undo.rows); setUndo(null); }}>撤销</button>
      </div>}
      <footer className={edges.bottom && !undo ? "is-raised" : ""}>
        <div className="fe-actions">
          <button className="fe-btn is-ghost" disabled={sameRows(rows, DEFAULT_ROWS)}
            onClick={() => { setUndo({ label: "已恢复默认分类", rows }); setRows(DEFAULT_ROWS); }}>恢复默认</button>
          <span className={`fe-status${dirty ? " is-dirty" : ""}`}>{savedFlash ? "已保存" : dirty ? "未保存" : ""}</span>
          <button className="fe-btn" onClick={() => { setRows(baseline); setUndo(null); onClose(); }}>取消</button>
          <button className="fe-btn is-primary" disabled={!dirty}
            onClick={() => { setBaseline(rows); setUndo(null); setSavedFlash(true); window.setTimeout(() => setSavedFlash(false), 1400); }}>保存</button>
        </div>
      </footer>
    </div>
  );
}

const LIST_SAMPLES = [
  ["https://github.com/zed-industries/zed/pull/18342", "chrome.exe · 刚刚"],
  ["明天下午三点开会，记得带上周报", "WeChat.exe · 3 分钟前"],
  ["fn render(&mut self, window: &mut Window) -> impl IntoElement", "Code.exe · 12 分钟前"],
  ["C:\\Projects\\eaclip\\README.md", "explorer.exe · 09:12"],
  ["收到，我这边处理完马上同步给你", "WXWork.exe · 09:41"],
  ["SELECT id, title FROM clip_items ORDER BY updated DESC", "Code.exe · 昨天"],
  ["图片 · 1920 × 1080", "Snipaste.exe · 昨天"],
  ["pwsh ./dev-cliphost-gpui.ps1 restart", "WindowsTerminal.exe · 昨天"],
  ["https://www.bilibili.com/video/BV1xx411c7mD", "msedge.exe · 10-21"],
  ["季度汇总 Q3：收入 +12%，成本 -4%", "EXCEL.EXE · 10-20"]
];

export function GpuiAlignmentFilterEditorsStage(): JSX.Element {
  const [popover, setPopover] = useState<Popover | null>("process-add");
  const [shown, setShown] = useState<Popover>("process-add");
  const [size, setSize] = useState<"normal" | "short" | "narrow">("normal");
  const [menuOpen, setMenuOpen] = useState(false);
  const win = size === "short" ? { width: 380, height: 440 } : size === "narrow" ? { width: 320, height: 600 } : { width: 380, height: 600 };
  const popWidth = Math.min(352, win.width - 16);
  const open = (next: Popover) => { setPopover(next); setShown(next); setMenuOpen(false); };
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => { if (event.key === "Escape") { setPopover(null); setMenuOpen(false); } };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  return (
    <div className="fe-design">
      <div className="fe-toolbar">
        <span>弹层</span>
        <div className="fe-segmented">
          {([["process-add", "添加进程筛选"], ["process-edit", "编辑进程筛选"], ["categories", "自定义分类"]] as const).map(([key, label]) =>
            <button key={key} className={popover === key ? "is-active" : ""} onClick={() => open(key)}>{label}</button>)}
        </div>
        <span>窗口</span>
        <div className="fe-segmented">
          {([["normal", "380 × 600"], ["short", "矮窗 380 × 440"], ["narrow", "窄窗 320 × 600"]] as const).map(([key, label]) =>
            <button key={key} className={size === key ? "is-active" : ""} onClick={() => setSize(key)}>{label}</button>)}
        </div>
        {!popover && <button className="fe-reopen" onClick={() => open(shown)}>重新打开</button>}
      </div>
      <div className="fe-stage-row">
        <div className="fe-window" style={{ width: win.width, height: win.height, ["--fe-pop-width" as string]: `${popWidth}px` }}>
          <div className="fe-titlebar">
            <div className="fe-views"><span className="is-active">剪贴板</span><span>收藏</span></div>
            <div className="fe-title-icons"><Icon name="pause" size={14} /><Icon name="pin" size={14} /><Icon name="gear" size={14} /><Icon name="close" size={14} /></div>
          </div>
          <div className="fe-search-row">
            <div className="fe-fake-search">搜索</div>
            <span className="fe-tab is-icon is-active"><Icon name="all" size={14} /></span>
            <span className="fe-tab">文本</span>
            {win.width > 340 && <span className="fe-tab">图片</span>}
            <span className="fe-tab is-process"><AppIcon source={SOURCES[0]} size={12} />Chrome · 微信</span>
            <button className={`fe-tab is-icon${menuOpen || popover ? " is-pressed" : ""}`} onClick={() => { setMenuOpen((value) => !value); setPopover(null); }} title="更多分类">
              <Icon name="more" size={14} />
            </button>
          </div>
          <div className="fe-list">
            {LIST_SAMPLES.map(([text, meta], index) => (
              <div key={index} className="fe-list-row"><b>{text}</b><small>{meta}</small><i>{index < 9 ? index + 1 : ""}</i></div>
            ))}
          </div>
          <div className="fe-footer-bar"><span>共 2,316 条</span></div>
          {menuOpen && <div className="fe-more-menu">
            <button onClick={() => open("process-add")}><Icon name="plus" size={14} />添加进程筛选…</button>
            <button onClick={() => open("categories")}><Icon name="all" size={14} />自定义分类…</button>
          </div>}
          {popover && <div className="fe-scrim" onMouseDown={() => setPopover(null)} />}
          {popover && <div className="fe-anchor">
            {popover === "categories"
              ? <CategoryPopover key={`c-${size}`} width={popWidth} onClose={() => setPopover(null)} />
              : <ProcessFilterPopover key={popover} mode={popover === "process-add" ? "add" : "edit"} onClose={() => setPopover(null)} />}
          </div>}
        </div>
        <aside className="fe-notes">
          {shown === "categories" ? <>
            <h4>自定义分类</h4>
            <ul>
              <li>从「⋯」下方弹出，右对齐，宽 352（窄窗随窗口收缩），高度随窗口剩余空间。</li>
              <li><b>头尾固定</b>：顶部为标题和分类栏预览，底部始终显示「恢复默认 · 取消 · 保存」。只有中间的分类列表滚动。</li>
              <li>恢复默认或移除分类后，底栏上方出现「已恢复默认分类，保存后生效 · 撤销」，保存按钮紧挨着。</li>
              <li>没有修改时「保存」置灰；有修改时状态显示「未保存」。</li>
              <li>列表上下还有内容时，头部／底部出现细阴影，提示可以滚动。</li>
              <li>说明文字收进标题旁的 ⓘ，不再占两行。</li>
            </ul>
            <p>试试切到「矮窗」后点「恢复默认」。</p>
          </> : <>
            <h4>{shown === "process-edit" ? "编辑进程筛选" : "添加进程筛选"}</h4>
            <ul>
              <li>改为与分类弹层相同的外壳：从「⋯」下方弹出，不再是居中的大卡片。</li>
              <li>顶部搜索可按软件名或进程名过滤；列表按最近使用排序，每行为图标、软件名和「进程 · 条数 · 最近时间」，整行点击选中。</li>
              <li>「当前前台软件」作为第一行特殊项，和普通软件一样勾选，不再是单独按钮。</li>
              <li>底部「标签名」可选填，留空时自动命名（GPUI 用前两个进程名，更多显示「等 N 个」），图标取第一个软件。</li>
              <li>已保存的筛选不再列在添加界面里。右键分类栏上的进程标签，直接打开「编辑」状态，底部可删除。</li>
              <li>软件名优先读 exe 的产品名称，读不到时用去掉 .exe 的进程名。</li>
            </ul>
          </>}
        </aside>
      </div>
    </div>
  );
}
