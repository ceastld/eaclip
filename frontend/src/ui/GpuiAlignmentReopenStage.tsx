import { useEffect, useMemo, useRef, useState, type MouseEvent } from "react";
import { NextIcon } from "./GpuiAlignmentNextStage";
import "./GpuiAlignmentReopenStage.css";

type Language = "zh" | "en";
type Mode = "manage" | "menu";
type HistoryRow = { id: string; name: string; path: string; recorded: readonly [string, string]; order: number; opened?: boolean; unavailable?: boolean };
type ExclusionRule = { id: string; path: string; descendants: boolean };
type Undo = { rows: HistoryRow[]; ruleId?: string; previousRules?: ExclusionRule[]; message: string };
type Modal = { kind: "exclude"; row: HistoryRow } | { kind: "clear" };

// Deliberately synthetic data: this stage never queries the host or the disk.
const INITIAL_ROWS: HistoryRow[] = [
  { id: "project", name: "产品方案", path: "D:\\Example\\工作\\产品方案", recorded: ["刚刚", "Just now"], order: 12, opened: true },
  { id: "downloads", name: "下载", path: "C:\\Example\\下载", recorded: ["5 分钟前", "5 min ago"], order: 11 },
  { id: "design", name: "设计资料", path: "D:\\Example\\项目\\秋季改版\\设计资料", recorded: ["18 分钟前", "18 min ago"], order: 10 },
  { id: "reports-work", name: "报表", path: "D:\\Example\\工作\\报表", recorded: ["今天 14:20", "Today 14:20"], order: 9 },
  { id: "reports-archive", name: "报表", path: "E:\\Example\\归档\\2025\\报表", recorded: ["今天 11:32", "Today 11:32"], order: 8 },
  { id: "network", name: "共享资料", path: "\\\\example-server\\团队资料\\共享资料", recorded: ["昨天 17:10", "Yesterday 17:10"], order: 7, unavailable: true },
  { id: "long", name: "最终交付与说明文档", path: "D:\\Example\\项目归档\\2026\\秋季产品与内容改版\\第三轮评审\\最终交付与说明文档", recorded: ["昨天 10:08", "Yesterday 10:08"], order: 6 },
  { id: "screenshots", name: "截图", path: "C:\\Example\\图片\\截图", recorded: ["10 月 20 日", "Oct 20"], order: 5 },
  { id: "old", name: "旧项目", path: "D:\\Example\\归档\\旧项目", recorded: ["9 月 12 日", "Sep 12"], order: 4 },
  { id: "assets", name: "素材", path: "D:\\Example\\内容\\素材", recorded: ["9 月 8 日", "Sep 8"], order: 3 },
  { id: "meeting", name: "会议纪要", path: "D:\\Example\\工作\\会议纪要", recorded: ["9 月 3 日", "Sep 3"], order: 2 },
  { id: "archive-draft", name: "草稿", path: "E:\\Example\\归档\\草稿", recorded: ["8 月 28 日", "Aug 28"], order: 1 },
  { id: "archive-reference", name: "参考文档", path: "E:\\Example\\归档\\旧项目\\参考文档", recorded: ["8 月 16 日", "Aug 16"], order: 0 }
];
const INITIAL_RULES: ExclusionRule[] = [{ id: "cache", path: "C:\\Example\\临时预览", descendants: true }];
const normalize = (path: string) => path.replace(/\//g, "\\").replace(/\\+$/, "").toLocaleLowerCase();
const matchesRule = (path: string, rule: ExclusionRule) => normalize(path) === normalize(rule.path)
  || (rule.descendants && normalize(path).startsWith(`${normalize(rule.path)}\\`));

export function GpuiAlignmentReopenStage({ language = "zh", initialMode = "manage", embedded = false, onFileMenuSettings }: {
  language?: Language; initialMode?: Mode; embedded?: boolean; onFileMenuSettings?: () => void;
}): JSX.Element {
  const copy = (zh: string, en: string) => language === "zh" ? zh : en;
  const [mode, setMode] = useState<Mode>(initialMode);
  const [rows, setRows] = useState<HistoryRow[]>(() => INITIAL_ROWS.map((row) => ({ ...row })));
  const [rules, setRules] = useState<ExclusionRule[]>(INITIAL_RULES);
  const [tab, setTab] = useState<"history" | "excluded">("history");
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [recording, setRecording] = useState(true);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [historyLimit, setHistoryLimit] = useState(200);
  const [menuLimit, setMenuLimit] = useState(10);
  const [launchMode, setLaunchMode] = useState<"direct" | "window">("direct");
  const [undo, setUndo] = useState<Undo | null>(null);
  const [toast, setToast] = useState<string | null>(null);
  const [modal, setModal] = useState<Modal | null>(null);
  const [descendants, setDescendants] = useState(false);
  const [removeExisting, setRemoveExisting] = useState(false);
  const [context, setContext] = useState<{ row: HistoryRow; x: number; y: number } | null>(null);
  const [more, setMore] = useState(false);
  const rootRef = useRef<HTMLElement>(null);
  const dialogRef = useRef<HTMLElement>(null);
  const contextRef = useRef<HTMLDivElement>(null);
  const allRef = useRef<HTMLInputElement>(null);
  const needle = query.trim().toLocaleLowerCase();
  const visible = useMemo(() => rows.filter((row) => `${row.name} ${row.path}`.toLocaleLowerCase().includes(needle))
    .sort((a, b) => b.order - a.order), [rows, needle]);
  const visibleRules = rules.filter((rule) => rule.path.toLocaleLowerCase().includes(needle));
  const chosen = visible.filter((row) => selected.has(row.id));
  const recent = rows.filter((row) => !row.opened && `${row.name} ${row.path}`.toLocaleLowerCase().includes(needle)).sort((a, b) => b.order - a.order).slice(0, menuLimit);
  const opened = INITIAL_ROWS.filter((row) => row.opened && `${row.name} ${row.path}`.toLocaleLowerCase().includes(needle));

  useEffect(() => { setMode(initialMode); }, [initialMode]);
  useEffect(() => { setSelected(new Set()); }, [query, tab]);
  useEffect(() => { if (allRef.current) allRef.current.indeterminate = chosen.length > 0 && chosen.length < visible.length; }, [chosen.length, visible.length]);
  useEffect(() => {
    if (!toast) return;
    const timer = window.setTimeout(() => setToast(null), 2800);
    return () => window.clearTimeout(timer);
  }, [toast]);
  useEffect(() => {
    if (!modal) return;
    const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    dialogRef.current?.querySelector<HTMLButtonElement>(".reopen-dialog-actions button")?.focus();
    return () => { if (previous?.isConnected) previous.focus(); };
  }, [modal]);
  useEffect(() => {
    if (!context) return;
    const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    contextRef.current?.querySelector<HTMLButtonElement>("button")?.focus();
    return () => { if (previous?.isConnected) previous.focus(); };
  }, [context]);

  function remove(ids: string[]) {
    const idSet = new Set(ids);
    const removed = rows.filter((row) => idSet.has(row.id));
    if (!removed.length) return;
    setRows((current) => current.filter((row) => !idSet.has(row.id)));
    setSelected(new Set()); setContext(null); setMore(false);
    setUndo({ rows: removed, message: copy(`已移除 ${removed.length} 条记录`, `Removed ${removed.length} record${removed.length > 1 ? "s" : ""}`) });
  }
  function restore() {
    if (!undo) return;
    setRows((current) => [...current, ...undo.rows.filter((row) => !current.some((present) => present.id === row.id))].sort((a, b) => b.order - a.order));
    if (undo.ruleId) setRules((current) => {
      const remaining = current.filter((rule) => rule.id !== undo.ruleId);
      return [...remaining, ...(undo.previousRules ?? []).filter((rule) => !remaining.some((item) => normalize(item.path) === normalize(rule.path)))];
    });
    setUndo(null);
    setToast(copy("已撤销，记录已恢复", "Undone. Records restored."));
  }
  function showContextAt(row: HistoryRow, clientX: number, clientY: number) {
    const rect = rootRef.current?.getBoundingClientRect();
    if (!rect) return;
    setContext({ row, x: Math.max(8, Math.min(clientX - rect.left, rect.width - 238)), y: Math.max(8, Math.min(clientY - rect.top, rect.height - 240)) });
    setMore(false);
  }
  function openContext(event: MouseEvent, row: HistoryRow) {
    event.preventDefault(); event.stopPropagation();
    showContextAt(row, event.clientX, event.clientY);
  }
  function beginExclude(row: HistoryRow) {
    setDescendants(false); setRemoveExisting(false); setContext(null); setModal({ kind: "exclude", row });
  }
  function confirmExclude(row: HistoryRow) {
    const rule = { id: `excluded-${row.id}-${Date.now()}`, path: row.path, descendants };
    const removed = removeExisting ? rows.filter((item) => matchesRule(item.path, rule)) : [];
    const previousRules = rules.filter((item) => normalize(item.path) === normalize(rule.path));
    setRules((current) => [...current.filter((item) => normalize(item.path) !== normalize(rule.path)), rule]);
    if (removeExisting) setRows((current) => current.filter((item) => !matchesRule(item.path, rule)));
    setSelected(new Set()); setModal(null);
    setUndo({ rows: removed, ruleId: rule.id, previousRules, message: copy("已设为不再记录", "Recording exclusion added") });
  }
  function openRow(row: HistoryRow) {
    setContext(null);
    setToast(row.unavailable ? copy("演示：当前无法访问此位置，记录仍保留", "Demo: this location is unavailable. Its record is kept.")
      : copy(`演示：打开「${row.name}」`, `Demo: open “${row.name}”`));
  }
  function toggle(id: string) {
    setSelected((current) => { const next = new Set(current); if (next.has(id)) next.delete(id); else next.add(id); return next; });
  }

  return <section ref={rootRef} className={`gpui-align-stage reopen-preview${embedded ? " is-embedded" : ""}`} data-gpui-alignment-stage="reopen"
    aria-label={copy("重开管理设计预览", "Reopen management design preview")}
    onKeyDown={(event) => { if (event.key === "Escape") {
      if (modal) setModal(null); else if (context) setContext(null); else if (more) setMore(false); else if (selected.size) setSelected(new Set()); else return;
      event.preventDefault(); event.stopPropagation();
    } }}>
    {!embedded && <div className="reopen-preview-caption"><span>{copy("设计预览 · 固定样例", "Design preview · sample data")}</span>
      <div className="reopen-mode"><button type="button" aria-pressed={mode === "menu"} onClick={() => setMode("menu")}>{copy("快捷重开", "Quick Reopen")}</button>
        <button type="button" aria-pressed={mode === "manage"} onClick={() => setMode("manage")}>{copy("历史管理", "Manage history")}</button></div>
    </div>}

    {mode === "manage" ? <>
      <header className="reopen-header"><div><div className="reopen-heading"><NextIcon name="folder-open" /><h2>{copy("重开", "Reopen")}</h2></div>
        <p>{copy("整理最近关闭的文件夹", "Organize recently closed folders")}</p></div>
        <button type="button" role="switch" aria-checked={recording} className={`reopen-record${recording ? " is-on" : ""}`}
          onClick={() => { setRecording((current) => !current); setUndo(null); }} title={copy("关闭后停止新增，已有记录仍可使用", "Turning this off stops new records; existing history remains available")}>
          <span className="reopen-switch"><i /></span>{recording ? copy("记录中", "Recording") : copy("已暂停记录", "Recording paused")}</button>
        <div className="reopen-more-wrap"><button className="reopen-icon-button" type="button" aria-label={copy("更多操作", "More")} aria-expanded={more}
          onClick={() => { setMore((current) => !current); setContext(null); }}><NextIcon name="more" /></button>
          {more && <div className="reopen-more-menu"><button type="button" disabled={!rows.length} onClick={() => { setModal({ kind: "clear" }); setMore(false); }}>
            <NextIcon name="delete" />{copy("清空全部历史…", "Clear all history…")}</button></div>}</div>
      </header>

      <div className="reopen-toolbar"><label className="reopen-search"><NextIcon name="search" /><input aria-label={copy("搜索目录名称或路径", "Search folders…")}
        placeholder={copy("搜索目录名称或路径", "Search folders…")} value={query} onChange={(event) => setQuery(event.target.value)} />
        {query && <button type="button" className="reopen-icon-button" aria-label={copy("清除搜索", "Clear search")} onClick={() => setQuery("")}><NextIcon name="close" size={13} /></button>}</label>
        <span className="reopen-sort-label">{copy("最近记录优先", "Latest first")}</span></div>

      <div className="reopen-tabs"><button type="button" aria-pressed={tab === "history"} onClick={() => setTab("history")}>{copy("历史记录", "History")}<span>{rows.length}</span></button>
        <button type="button" aria-pressed={tab === "excluded"} onClick={() => setTab("excluded")}>{copy("不再记录", "Excluded")}<span>{rules.length}</span></button></div>

      {!recording && <div className="reopen-paused"><NextIcon name="pause" size={14} />{copy("已暂停新增记录，已有历史仍可打开和整理。", "New recording is paused. Existing history can still be opened and organized.")}</div>}

      {tab === "history" ? <>
        <div className="reopen-selection"><label><input ref={allRef} type="checkbox" aria-label={copy("全选当前筛选结果", "Select all current results")}
          checked={visible.length > 0 && chosen.length === visible.length} disabled={!visible.length}
          onChange={(event) => setSelected(event.target.checked ? new Set(visible.map((row) => row.id)) : new Set())} />
          <span>{chosen.length ? copy(`已选 ${chosen.length} 条`, `${chosen.length} selected`) : needle ? copy(`当前搜索结果 ${visible.length} 条`, `${visible.length} search results`) : copy(`全部 ${rows.length} 条`, `${rows.length} records`)}</span></label>
          {chosen.length > 0 ? <button className="reopen-remove-action" type="button" onClick={() => remove(chosen.map((row) => row.id))}><NextIcon name="delete" size={14} />{copy("移除记录", "Remove records")}</button>
            : <span>{copy("最近记录", "Last recorded")}</span>}
        </div>
        <div className="reopen-list" role="list" aria-label={copy("重开历史记录", "Reopen history")}>
          {visible.length === 0 ? <div className="reopen-empty"><NextIcon name={needle ? "search" : "folder-open"} size={28} /><strong>{needle ? copy("没有找到匹配的记录", "No matching records") : copy("暂无重开历史", "No Reopen history yet")}</strong>
            <p>{needle ? copy("试试目录名或路径中的其他文字。", "Try another part of a folder name or path.") : recording ? copy("关闭资源管理器窗口或标签页后，目录会记录在这里。", "Folders appear here after their File Explorer window or tab closes.") : copy("开启记录后，新关闭的目录会显示在这里。", "Turn on recording to collect newly closed folders.")}</p>
            {needle && <button type="button" onClick={() => setQuery("")}>{copy("清除搜索", "Clear search")}</button>}</div>
            : visible.map((row) => <div role="listitem" key={row.id} className={`reopen-row${selected.has(row.id) ? " is-selected" : ""}`} onContextMenu={(event) => openContext(event, row)}>
              <input type="checkbox" aria-label={copy(`选择 ${row.name}，${row.path}`, `Select ${row.name}, ${row.path}`)} checked={selected.has(row.id)} onChange={() => toggle(row.id)} />
              <NextIcon name={row.opened ? "folder-open" : "folder-closed"} size={19} />
              <button type="button" className="reopen-row-main" onClick={() => openRow(row)} onKeyDown={(event) => {
                if ((event.shiftKey && event.key === "F10") || event.key === "ContextMenu") { event.preventDefault(); const rect = event.currentTarget.getBoundingClientRect(); showContextAt(row, rect.right - 15, rect.top + 10); }
              }}><span className="reopen-row-name">{row.name}{row.opened && <small>{copy("当前已打开", "Open now")}</small>}{row.unavailable && <small className="is-unavailable">{copy("暂不可用", "Unavailable")}</small>}</span>
                <span className="reopen-row-path" title={row.path}>{row.path}</span></button>
              <span className="reopen-row-time">{row.recorded[language === "zh" ? 0 : 1]}</span>
              <button className="reopen-icon-button reopen-row-more" type="button" aria-label={copy(`管理 ${row.name}`, `Manage ${row.name}`)} onClick={(event) => openContext(event, row)}><NextIcon name="more" size={15} /></button>
            </div>)}
        </div>
      </> : <>
        <p className="reopen-excluded-hint">{copy("这些目录以后关闭时不再加入历史。解除规则不会恢复已移除的记录。", "These folders will not be recorded when closed. Removing a rule does not restore removed records.")}</p>
        <div className="reopen-list" role="list" aria-label={copy("不再记录的目录", "Excluded folders")}>
          {!visibleRules.length ? <div className="reopen-empty"><NextIcon name="folder-closed" size={28} /><strong>{copy("没有匹配的排除规则", "No matching exclusions")}</strong><p>{copy("在历史条目的更多菜单中选择「不再记录此目录」。", "Choose “Stop recording this folder” from a history row’s menu.")}</p></div>
            : visibleRules.map((rule) => <div role="listitem" className="reopen-exclusion" key={rule.id}><NextIcon name="folder-closed" size={19} /><div><strong title={rule.path}>{rule.path}</strong>
              <span>{rule.descendants ? copy("此目录及其子目录", "Include subfolders") : copy("仅此目录", "This folder only")}</span></div>
              <button type="button" onClick={() => { setRules((current) => current.filter((item) => item.id !== rule.id)); setUndo(null); setToast(copy("已解除规则；此目录以后关闭时会重新记录", "Exclusion removed. Future closes will be recorded.")); }}>{copy("解除", "Remove")}</button></div>)}
        </div>
      </>}

      {undo && <div className="reopen-undo" role="status"><span>{undo.message} · {copy("实际文件夹未受影响", "Folders are unchanged")}</span><button type="button" onClick={restore}>{copy("撤销", "Undo")}</button>
        <button type="button" className="reopen-icon-button" aria-label={copy("关闭提示", "Dismiss")} onClick={() => setUndo(null)}><NextIcon name="close" size={13} /></button></div>}
      <footer className="reopen-footer"><button type="button" className="reopen-settings-toggle" aria-expanded={settingsOpen} onClick={() => setSettingsOpen((current) => !current)}><NextIcon name="gear" size={14} />{copy("记录设置", "History settings")}<NextIcon name={settingsOpen ? "collapse" : "chevron-right"} size={11} /></button>
        <button type="button" className="reopen-settings-toggle" onClick={() => onFileMenuSettings ? onFileMenuSettings() : setToast(copy("演示：打开现有文件菜单设置", "Demo: open existing File menu settings"))}>{copy("文件菜单设置", "File menu settings")}</button>
        <span>{copy("移除记录不会删除实际文件夹", "Removing records does not delete folders")}</span></footer>
      {settingsOpen && <div className="reopen-settings"><label>{copy("历史记录上限", "History limit")}<input type="number" min={1} max={2000} value={historyLimit} onChange={(event) => {
        const value = Math.max(1, Math.min(2000, Math.trunc(Number(event.target.value) || 1))); setHistoryLimit(value); setMenuLimit((current) => Math.min(current, value)); setUndo(null);
      }} /><span>{copy("条", "records")}</span></label>
        <label>{copy("菜单显示数量", "Menu items")}<input type="number" min={1} max={Math.min(100, historyLimit)} value={menuLimit} onChange={(event) => { setMenuLimit(Math.max(1, Math.min(100, historyLimit, Math.trunc(Number(event.target.value) || 1)))); setUndo(null); }} /><span>{copy("条", "folders")}</span></label>
        <label className="reopen-launch-mode">{copy("运行独立重开动作时", "When running the Reopen action")}<select aria-label={copy("运行独立重开动作时", "When running the Reopen action")} value={launchMode} onChange={(event) => { setLaunchMode(event.target.value as "direct" | "window"); setUndo(null); }}>
          <option value="direct">{copy("直接重开最近目录", "Reopen the latest folder directly")}</option><option value="window">{copy("显示快捷重开窗", "Show the Quick Reopen window")}</option></select></label>
        <p>{copy("调小上限不会立即删除记录；下次记录目录时按新上限整理。菜单不显示当前已打开的目录。", "Lowering the limit does not remove records immediately. It applies on the next recording. Open folders are excluded from the menu.")}</p></div>}
    </> : <div className="reopen-menu-demo"><div className="reopen-menu-intro"><strong>{copy("重开", "Reopen")}</strong><span>{copy("单击打开 · 右键管理记录", "Click to open · right-click to manage")}</span></div>
      <div className="reopen-quick-menu"><label className="reopen-search reopen-quick-search"><NextIcon name="search" /><input aria-label={copy("搜索重开目录", "Search Reopen folders")} placeholder={copy("搜索目录名称或路径", "Search folders…")} value={query} onChange={(event) => setQuery(event.target.value)} />
        {query && <button type="button" className="reopen-icon-button" aria-label={copy("清除搜索", "Clear search")} onClick={() => setQuery("")}><NextIcon name="close" size={13} /></button>}</label>
        <div className="reopen-menu-label">{copy("当前已打开", "Open now")}</div>
        {opened.map((row) => <button type="button" key={row.id} onClick={() => openRow(row)} title={row.path}><NextIcon name="folder-open" /><span>{row.name}</span><small>{copy("切换到", "Switch to")}</small></button>)}
        {!opened.length && <p className="reopen-menu-empty">{copy("没有匹配的已打开目录", "No matching open folders")}</p>}
        <div className="reopen-menu-divider" /><div className="reopen-menu-label">{copy("最近关闭", "Recently closed")}</div>
        {!recent.length && <p className="reopen-menu-empty">{needle ? copy("没有匹配的历史记录", "No matching history") : copy("暂无记录", "No recent folders")}</p>}
        <div className="reopen-menu-recent">{recent.map((row) => <div className="reopen-quick-row" key={row.id} onContextMenu={(event) => openContext(event, row)}>
          <button type="button" onClick={() => openRow(row)} title={row.path}><NextIcon name="folder-closed" /><span>{row.name}<small>{row.path}</small></span>{row.unavailable && <small>{copy("暂不可用", "Unavailable")}</small>}</button>
          <button type="button" className="reopen-icon-button" aria-label={copy(`管理 ${row.name}`, `Manage ${row.name}`)} onClick={(event) => openContext(event, row)}><NextIcon name="more" size={14} /></button></div>)}</div>
        <div className="reopen-menu-divider" /><button type="button" className="reopen-manage-link" onClick={() => { setMode("manage"); setTab("history"); }}><NextIcon name="gear" /><span>{copy("管理重开历史…", "Manage Reopen history…")}</span><NextIcon name="chevron-right" size={12} /></button>
      </div><p className="reopen-menu-note">{copy("已打开目录和历史分开显示；即使没有历史，也能进入管理。", "Open folders and history are separate. Management remains available even when history is empty.")}</p>
      {undo && <div className="reopen-menu-undo" role="status">{undo.message}<button type="button" onClick={restore}>{copy("撤销", "Undo")}</button></div>}
    </div>}

    {context && <><button className="reopen-dismiss" type="button" aria-label={copy("关闭操作菜单", "Close actions")} onClick={() => setContext(null)} />
      <div ref={contextRef} className="reopen-context" role="menu" style={{ left: context.x, top: context.y }}><div title={context.row.path}>{context.row.name}</div>
        <button role="menuitem" type="button" onClick={() => openRow(context.row)}><NextIcon name="folder-open" size={14} />{copy("打开", "Open")}</button>
        <button role="menuitem" type="button" onClick={() => remove([context.row.id])}><NextIcon name="delete" size={14} />{copy("从重开历史移除", "Remove from Reopen history")}</button>
        <button role="menuitem" type="button" onClick={() => beginExclude(context.row)}><NextIcon name="pause" size={14} />{copy("不再记录此目录…", "Stop recording this folder…")}</button>
        <button role="menuitem" type="button" onClick={() => { setContext(null); setToast(copy(`演示：复制路径 ${context.row.path}`, `Demo: copy path ${context.row.path}`)); }}><NextIcon name="copy" size={14} />{copy("复制路径", "Copy path")}</button>
        <div className="reopen-menu-divider" /><button role="menuitem" type="button" onClick={() => { setContext(null); setToast(copy("演示：已添加到文件菜单，使用现有自定义目录列表", "Demo: added to the existing File menu folder list")); }}><NextIcon name="plus" size={14} />{copy("添加到文件菜单", "Add to File menu")}</button>
      </div></>}

    {modal && <div className="reopen-modal-shade" onClick={() => setModal(null)}><section ref={dialogRef} role="dialog" aria-modal="true" aria-labelledby="reopen-dialog-title" className="reopen-dialog" onClick={(event) => event.stopPropagation()} onKeyDown={(event) => {
      if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); setModal(null); }
      if (event.key !== "Tab") return;
      const controls = [...event.currentTarget.querySelectorAll<HTMLElement>("button:not([disabled]), input:not([disabled]), select:not([disabled])")];
      const first = controls[0]; const last = controls[controls.length - 1];
      if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last?.focus(); }
      if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first?.focus(); }
    }}>
      <h3 id="reopen-dialog-title">{modal.kind === "clear" ? copy("清空全部重开历史？", "Clear all Reopen history?") : copy("不再记录此目录", "Stop recording this folder")}</h3>
      {modal.kind === "clear" ? <><p>{copy(`将移除全部 ${rows.length} 条历史记录，包括当前搜索结果之外的记录。`, `All ${rows.length} records will be removed, including those outside the current search.`)}</p>
        <p>{copy("不会删除实际文件夹，不影响「不再记录」规则，也不会关闭记录开关。", "Folders and exclusion rules are unchanged. Recording stays as it is.")}</p></>
        : <><code>{modal.row.path}</code><p>{copy("此目录以后关闭时不再加入重开历史。", "Future closes of this folder will not be added to Reopen history.")}</p>
          <label><input type="checkbox" checked={descendants} onChange={(event) => setDescendants(event.target.checked)} />{copy("同时包含所有子目录", "Also exclude all subfolders")}</label>
          <label><input type="checkbox" checked={removeExisting} onChange={(event) => setRemoveExisting(event.target.checked)} />{copy("同时移除现有的匹配历史记录", "Also remove existing matching records")}</label>
          <p className="reopen-dialog-hint">{copy(`将移除 ${removeExisting ? rows.filter((row) => matchesRule(row.path, { id: "preview", path: modal.row.path, descendants })).length : 0} 条现有历史记录。`, `${removeExisting ? rows.filter((row) => matchesRule(row.path, { id: "preview", path: modal.row.path, descendants })).length : 0} existing records will be removed.`)}</p>
          <p className="reopen-dialog-hint">{copy("实际文件夹不会受影响，可在「不再记录」中解除。", "Folders are unchanged. Remove this rule in Excluded at any time.")}</p></>}
      <div className="reopen-dialog-actions"><button type="button" autoFocus onClick={() => setModal(null)}>{copy("取消", "Cancel")}</button><button type="button" className="reopen-primary" onClick={() => {
        if (modal.kind === "clear") { remove(rows.map((row) => row.id)); setModal(null); } else confirmExclude(modal.row);
      }}>{modal.kind === "clear" ? copy("清空历史", "Clear history") : copy("确定", "Confirm")}</button></div>
    </section></div>}
    {toast && <div className="reopen-toast" role="status">{toast}</div>}
  </section>;
}
