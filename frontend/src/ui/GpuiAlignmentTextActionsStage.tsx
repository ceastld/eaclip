import { useEffect, useMemo, useRef, useState } from "react";
import { NextIcon } from "./GpuiAlignmentNextStage";
import { createTextRuleFixtures, filterTextRuleFixtures, previewTextRule, TEXT_RULE_KIND_LABELS, type TextRuleKind, type TextRulePreview } from "./textActionsPreviewModel";
import "./GpuiAlignmentTextActionsStage.css";

export function GpuiAlignmentTextActionsStage({ initialMode = "use", onModeChange }: { initialMode?: "use" | "manage"; onModeChange?: (mode: "use" | "manage") => void }): JSX.Element {
  const [mode, setMode] = useState(initialMode);
  const [rules, setRules] = useState(createTextRuleFixtures);
  const [group, setGroup] = useState("all");
  const [scope, setScope] = useState("all");
  const [createPicker, setCreatePicker] = useState(false);
  const [createAdvanced, setCreateAdvanced] = useState(false);
  const [query, setQuery] = useState("");
  const [selectedId, setSelectedId] = useState("rule-1");
  const [draft, setDraft] = useState<TextRulePreview | null>(null);
  const [input, setInput] = useState(rules[0].sample);
  const [showDetails, setShowDetails] = useState(false);
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [notice, setNotice] = useState("");
  const [deleted, setDeleted] = useState<{ rule: TextRulePreview; index: number } | null>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const groups = [...new Set(rules.map((rule) => rule.group).filter(Boolean))];
  const scopedRules = useMemo(() => rules.filter((rule) => scope === "all" || (scope === "insert" ? rule.kind === "Send"
    : scope === "external" ? rule.kind === "QuickerAction" || rule.kind === "ZExpression" : rule.kind !== "Send" && rule.kind !== "QuickerAction" && rule.kind !== "ZExpression")), [rules, scope]);
  const visibleGroups = groups.filter((name) => scopedRules.some((rule) => rule.group === name));
  const filtered = useMemo(() => filterTextRuleFixtures(scopedRules, group, query), [scopedRules, group, query]);
  // The execution target must come from the current filtered results immediately.
  // Do not wait for the state-cleanup effect to retire an old, now hidden rule.
  const selected = filtered.find((rule) => rule.id === selectedId) ?? filtered[0];
  const active = draft ?? selected;
  const output = active ? previewTextRule(active, input) : null;
  const dirty = Boolean(draft);

  useEffect(() => {
    if (dirty || filtered.some((rule) => rule.id === selectedId)) return;
    setSelectedId(filtered[0]?.id ?? "");
    setInput(filtered[0]?.sample ?? "");
  }, [filtered, selectedId, dirty]);

  useEffect(() => {
    if (!notice) return;
    const timer = window.setTimeout(() => setNotice(""), 4500);
    return () => window.clearTimeout(timer);
  }, [notice]);

  const select = (rule: TextRulePreview) => {
    if (dirty && rule.id !== draft?.id) { setNotice("先保存或取消当前编辑，草稿会留在右侧。"); setShowDetails(true); return; }
    setSelectedId(rule.id); setInput(rule.sample); setShowDetails(mode === "manage"); setShowAdvanced(false); setNotice("");
  };
  const run = (rule: TextRulePreview) => setNotice(`演示：${rule.kind === "Send" ? "插入" : rule.kind === "QuickerAction" ? "运行" : "使用"}「${rule.title}」${rule.kind === "Send" || rule.kind === "QuickerAction" ? "。" : "替换选中文字。"}`);
  const changeMode = (next: "use" | "manage") => {
    if (dirty) { setNotice("先保存或取消当前编辑，草稿会留在右侧。"); return; }
    setMode(next); setShowDetails(false); onModeChange?.(next);
  };
  const actionLabel = (rule: TextRulePreview) => rule.kind === "Send" ? "插入这段文字" : rule.kind === "QuickerAction" ? "运行这个动作" : "替换选中文字";
  const markCommon = (rule: TextRulePreview) => {
    setRules((current) => current.map((item) => item.id === rule.id ? { ...item, common: !item.common } : item));
    if (draft?.id === rule.id) setDraft({ ...draft, common: !rule.common });
  };
  const save = () => {
    if (!draft?.title.trim()) { setNotice("给操作起个容易搜索的名称。"); return; }
    const saved = { ...draft, title: draft.title.trim(), group: draft.group.trim() };
    setRules((current) => current.some((rule) => rule.id === saved.id)
      ? current.map((rule) => rule.id === saved.id ? saved : rule) : [...current, saved]);
    setSelectedId(saved.id); setDraft(null); setNotice("已保存到本页样例。刷新页面恢复原样。");
  };
  const create = (kind: TextRuleKind) => {
    if (dirty) { setNotice("先保存或取消当前编辑。"); setShowDetails(true); return; }
    setDraft({ ...createTextRuleFixtures()[8], id: `new-${Date.now()}`, title: "", description: "", group: groups.includes(group) ? group : "", kind, operation: "去除空行", common: false, find: "", replacement: "", prefix: "", suffix: "", body: kind === "ZExpression" ? "$={text}" : "", output: "", exampleSignature: "" });
    setCreatePicker(false); setCreateAdvanced(false);
    setInput("在这里输入一段样例文字"); setShowDetails(true); setShowAdvanced(false); setNotice("");
  };
  const patch = (values: Partial<TextRulePreview>) => setDraft((current) => current ? { ...current, ...values } : current);
  const remove = () => {
    if (!selected || dirty) return;
    setDeleted({ rule: selected, index: rules.indexOf(selected) });
    setRules((current) => current.filter((rule) => rule.id !== selected.id));
    setSelectedId(""); setShowDetails(false); setNotice("已从本页样例移除，可撤销。");
  };
  const changeGroup = (next: string) => { setGroup(next); if (!dirty) setShowDetails(false); };

  return <div ref={rootRef} className={`text-rules-preview is-${mode}${showDetails ? " has-detail" : ""}`} onKeyDown={(event) => {
    if (event.nativeEvent.isComposing) return;
    if (event.key === "Escape" && createPicker) { event.preventDefault(); setCreatePicker(false); return; }
    if (event.key === "Escape" && mode === "use" && showDetails) { event.preventDefault(); setShowDetails(false); return; }
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "f") { event.preventDefault(); searchRef.current?.focus(); }
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s" && dirty) { event.preventDefault(); save(); }
  }} onPointerDown={(event) => { if (createPicker && event.target instanceof Element && !event.target.closest(".text-rules-add")) setCreatePicker(false); }}>
    <header className="text-rules-caption"><NextIcon name="text" size={15} /><strong>文本操作</strong><span>超级菜单</span>
      <div className="text-rules-modes" aria-label="文本操作视角">{(["use", "manage"] as const).map((value) => <button type="button" key={value} aria-pressed={mode === value} onClick={() => changeMode(value)}>{value === "use" ? "使用" : "管理"}</button>)}</div><span className="text-rules-proposal">设计提案</span></header>
    <div className="text-rules-toolbar">
      <label className="text-rules-search"><NextIcon name="search" size={15} /><input ref={searchRef} aria-label="搜索文本操作" placeholder="搜索名称、用途、类型…" value={query}
        onChange={(event) => setQuery(event.target.value)} />{query ? <button type="button" aria-label="清空搜索" onClick={() => setQuery("")}><NextIcon name="close" size={12} /></button> : <kbd>Ctrl F</kbd>}</label>
      {mode === "manage" ? <div className="text-rules-add"><button type="button" className="text-rules-primary" aria-expanded={createPicker} onClick={() => setCreatePicker(!createPicker)}><NextIcon name="plus" size={14} />添加操作</button>
        {createPicker && <div className="text-rules-create-menu" role="menu" aria-label="选择操作用途"><strong>你想对文字做什么？</strong>{([ ["Internal", "清理 / 格式化", "去空行、整理 JSON"], ["SingleReplace", "查找替换", "替换文字，可选正则"], ["Pair", "添加前后缀", "引号、括号、Markdown 标记"], ["Send", "插入文本", "发送预设文字，不需要选区"] ] as const).map(([kind, title, description]) => <button type="button" role="menuitem" key={kind} onClick={() => create(kind)}><span>{title}</span><small>{description}</small></button>)}
          <button type="button" role="menuitem" className="text-rules-create-advanced" onClick={() => setCreateAdvanced(!createAdvanced)}><span>高级扩展</span><NextIcon name="chevron-right" size={11} /></button>
          {createAdvanced && <>{([ ["ZExpression", "表达式"], ["QuickerAction", "启动 Quicker 动作"] ] as const).map(([kind, title]) => <button type="button" role="menuitem" key={kind} onClick={() => create(kind)}><span>{title}</span></button>)}</>}
        </div>}</div>
        : <span className="text-rules-use-hint">选中文字 → 选择操作</span>}
    </div>
    <div className="text-rules-scopes" aria-label="文本操作用途">{mode === "use" && <button type="button" aria-pressed={group === "common"} onClick={() => { setScope("all"); changeGroup(group === "common" ? "all" : "common"); }}><NextIcon name="star" size={11} />常用</button>}{[["all", "全部"], ["transform", "处理选中文字"], ["insert", "插入文本"], ["external", "高级扩展"]].map(([id, label]) =>
      <button key={id} type="button" aria-pressed={scope === id} onClick={() => { setScope(id); setGroup("all"); if (!dirty) setShowDetails(false); }}>{label}</button>)}</div>
    <div className="text-rules-workspace">
      <nav className="text-rules-groups" aria-label="文本操作分组">
        {[{ id: "all", label: "全部操作", count: scopedRules.length, icon: "all" as const }, { id: "common", label: "常用", count: scopedRules.filter((rule) => rule.common).length, icon: "star" as const }].map((item) =>
          <button type="button" key={item.id} className={group === item.id ? "is-active" : ""} aria-pressed={group === item.id} onClick={() => changeGroup(item.id)}><NextIcon name={item.icon} size={14} /><span>{item.label}</span><small>{item.count}</small></button>)}
        <span className="text-rules-groups-label">分组</span>
        {visibleGroups.map((name) => <button type="button" key={name} aria-pressed={group === name} className={group === name ? "is-active" : ""} onClick={() => changeGroup(name)}>
          <NextIcon name="folder-closed" size={14} /><span>{name}</span><small>{scopedRules.filter((rule) => rule.group === name).length}</small></button>)}
        <p>按用途分组，<br />不必记住操作类型。</p>
      </nav>
      <section className="text-rules-list-pane" aria-label="文本操作列表">
        <div className="text-rules-list-heading"><strong>{group === "all" ? "全部操作" : group === "common" ? "常用操作" : group}</strong><span>{filtered.length} 项{query ? "匹配" : ""}</span></div>
        <ul className="text-rules-list" aria-label="操作" onKeyDown={(event) => {
          if (event.nativeEvent.isComposing || event.target !== document.activeElement) return;
          if (!(event.target instanceof HTMLElement) || !event.target.classList.contains("text-rules-select")) return;
          if (event.key === "Enter" && mode === "use" && selected) { event.preventDefault(); if (!event.repeat) run(selected); return; }
          if (!["ArrowDown", "ArrowUp"].includes(event.key)) return;
          event.preventDefault();
          const index = filtered.findIndex((rule) => rule.id === selected?.id);
          const next = filtered[Math.max(0, Math.min(filtered.length - 1, index + (event.key === "ArrowDown" ? 1 : -1)))];
          if (next) { select(next); rootRef.current?.querySelector<HTMLButtonElement>(`[data-rule-id="${next.id}"] .text-rules-select`)?.focus(); }
        }}>
          {filtered.map((rule) => <li key={rule.id} data-rule-id={rule.id} className={rule.id === selected?.id ? "is-selected" : ""}>
            <button type="button" className="text-rules-select" aria-pressed={rule.id === selected?.id} onClick={() => select(rule)}>
              <span className={`text-rules-kind is-${rule.kind}`}>{rule.kind === "SingleReplace" ? "Aa" : rule.kind === "Pair" ? "[ ]" : rule.kind === "Internal" ? "≡" : rule.kind === "ZExpression" ? "ƒ" : rule.kind === "Send" ? "T" : "↗"}</span>
              <span className="text-rules-row-text"><strong>{rule.title}</strong><span>{rule.description}</span>{mode === "manage" && <small>{rule.group || "未分组"}<i />{TEXT_RULE_KIND_LABELS[rule.kind]}</small>}</span>
            </button>
            <button type="button" className={`text-rules-row-star${rule.common ? " is-common" : ""}`} aria-label={`${rule.common ? "取消常用" : "设为常用"} ${rule.title}`} aria-pressed={rule.common} onClick={() => markCommon(rule)}><NextIcon name="star" size={13} /></button>
          </li>)}
          {filtered.length === 0 && <li className="text-rules-empty"><NextIcon name="search" size={22} /><strong>没有找到操作</strong><p>换个用途关键词，或查看全部分组。</p><button type="button" onClick={() => { setQuery(""); setScope("all"); changeGroup("all"); }}>显示全部操作</button></li>}
        </ul>
      </section>
      <section className={`text-rules-detail${dirty ? " is-editing" : ""}`} aria-label={dirty ? "编辑操作" : "操作详情"}>
        <button type="button" className="text-rules-back" onClick={() => setShowDetails(false)}><NextIcon name="chevron-left" size={13} />返回操作列表{dirty && " · 草稿保留"}</button>
        {active ? <>
          <div className="text-rules-detail-scroll">
            <header className="text-rules-detail-heading"><div><small>{dirty ? "编辑操作" : mode === "use" ? active.group || "未分组" : TEXT_RULE_KIND_LABELS[active.kind]}</small><h2>{active.title || "新建文本操作"}</h2></div>
              {!dirty && mode === "manage" && <button type="button" onClick={() => { setDraft({ ...active }); setShowAdvanced(false); }}><NextIcon name="edit" size={13} />编辑</button>}</header>
            {!dirty && <><p className="text-rules-description">{active.description}</p><div className="text-rules-detail-meta"><span>{active.group || "未分组"}</span><button type="button" className={active.common ? "is-common" : ""} aria-pressed={active.common} onClick={() => markCommon(active)}><NextIcon name="star" size={12} />{active.common ? "已设为常用" : "设为常用"}</button></div></>}
            {dirty && <div className="text-rules-editor">
              <label>名称<input aria-label="操作名称" value={draft!.title} placeholder="例如：去掉行首空格" onChange={(event) => patch({ title: event.target.value })} /></label>
              <div className="text-rules-editor-pair"><label>分组<input aria-label="操作分组" value={draft!.group} list="text-rule-groups" placeholder="未分组" onChange={(event) => patch({ group: event.target.value })} /></label><datalist id="text-rule-groups">{groups.map((name) => <option key={name} value={name} />)}</datalist>
                <label>类型<select aria-label="操作类型" value={draft!.kind} onChange={(event) => patch({ kind: event.target.value as TextRuleKind })}>{Object.entries(TEXT_RULE_KIND_LABELS).map(([id, name]) => <option key={id} value={id}>{name}</option>)}</select></label></div>
              {active.kind === "SingleReplace" ? <><label>查找<input aria-label="查找内容" value={active.find} onChange={(event) => patch({ find: event.target.value })} /></label><label>替换为<input aria-label="替换内容" value={active.replacement} placeholder="留空即删除匹配内容" onChange={(event) => patch({ replacement: event.target.value })} /></label><label className="text-rules-check"><input type="checkbox" checked={active.regex} onChange={(event) => patch({ regex: event.target.checked })} />使用正则表达式</label></>
                : active.kind === "Pair" ? <div className="text-rules-editor-pair"><label>前缀<input value={active.prefix} onChange={(event) => patch({ prefix: event.target.value })} /></label><label>后缀<input value={active.suffix} onChange={(event) => patch({ suffix: event.target.value })} /></label></div>
                : active.kind === "Internal" ? <label>内置处理<select value={active.operation} onChange={(event) => patch({ operation: event.target.value })}>{["去除空行", "去除空白行", "规范粘贴", "格式化 JSON", "压缩 JSON"].map((name) => <option key={name}>{name}</option>)}</select></label>
                : active.kind === "QuickerAction" ? <label>动作 ID<input value={active.body} placeholder="填写现有动作 ID，由动作自身处理" onChange={(event) => patch({ body: event.target.value })} /></label>
                : <label>{active.kind === "Send" ? "发送内容" : "表达式"}<textarea rows={3} value={active.body} onChange={(event) => patch({ body: event.target.value })} /></label>}
              <button type="button" className="text-rules-disclosure" aria-expanded={showAdvanced} onClick={() => setShowAdvanced(!showAdvanced)}><NextIcon name="chevron-right" size={11} />补充说明与输出选项</button>
              {showAdvanced && <div className="text-rules-advanced"><label>说明<input value={active.description} onChange={(event) => patch({ description: event.target.value })} /></label><p>原有模拟输入、输入延迟、转义及正则选项在此按类型展开；本提案不改它们的保存语义。</p></div>}
            </div>}
            {!dirty && mode === "manage" && <div className="text-rules-config-summary"><span>处理方式</span><code>{active.kind === "SingleReplace" ? `${active.find || "（未设置）"}  →  ${active.replacement || "（空）"}` : active.kind === "Pair" ? `${active.prefix}文字${active.suffix}` : active.kind === "Internal" ? active.operation : active.kind === "Send" ? "发送预设文字" : active.kind === "QuickerAction" ? "调用已有动作" : "通过表达式转换"}</code></div>}
            <section className="text-rules-try" aria-label="样例试用"><div className="text-rules-try-heading"><h3>看看处理结果</h3><button type="button" onClick={() => setInput(active.sample)}>恢复样例</button></div>
              <label>输入<textarea aria-label="样例输入" rows={3} value={input} maxLength={4000} placeholder={active.kind === "Send" ? "发送文本不需要输入" : "输入样例文字"} disabled={active.kind === "Send"} onChange={(event) => setInput(event.target.value)} /></label>
              <label className="text-rules-output-label"><span>{active.kind === "QuickerAction" ? "动作行为" : "输出"} <small>{active.kind === "QuickerAction" ? "不返回处理文本" : output?.limited ? "固定效果示意" : `${output?.text.length ?? 0} 字符`}</small></span><textarea aria-label="样例输出" rows={3} value={output?.text ?? ""} readOnly /></label>
              <p>{output?.limited ? "此处仅展示固定样例，不执行表达式、未知正则或 Quicker 动作。" : "仅处理本页样例文字，不读取选中内容或写入剪贴板。"}</p>
            </section>
          </div>
          <footer className="text-rules-detail-footer">{dirty ? <><span>草稿仅保留在本页</span><button type="button" onClick={() => { setDraft(null); setInput(selected?.sample ?? ""); }}>取消</button><button type="button" className="text-rules-primary" onClick={save}>保存操作</button></> : mode === "manage" ? <><button type="button" className="text-rules-delete" onClick={remove}><NextIcon name="delete" size={13} />删除</button><span>用于处理所选文本</span></> : <><button type="button" aria-label="管理当前操作" className="text-rules-manage-link" onClick={() => changeMode("manage")}><NextIcon name="sliders" size={13} />管理</button><button type="button" className="text-rules-primary text-rules-apply" title="仅演示，不改变选中文本、剪贴板或运行外部动作" onClick={() => run(active)}>{actionLabel(active)}<NextIcon name="chevron-right" size={13} /></button></>}</footer>
        </> : <div className="text-rules-detail-empty"><NextIcon name="text" size={28} /><h2>选择一个操作</h2><p>查看规则，试用效果，<br />需要时再编辑参数。</p></div>}
      </section>
    </div>
    {mode === "use" && !showDetails && active && <div className="text-rules-use-actions"><span><strong>{active.title}</strong><small>↑↓ 选择 · Enter 演示执行</small></span><button type="button" onClick={() => setShowDetails(true)}>查看效果</button><button type="button" className="text-rules-primary" title="仅演示，不改变选中文字、剪贴板或运行外部动作" onClick={() => run(active)}>{actionLabel(active)}</button></div>}
    <footer className="text-rules-status"><span className="text-rules-status-dot" /><span role="status">{notice || "40 条固定样例 · 常用与样例试用为待确认提案"}</span>{deleted && <button type="button" onClick={() => { setRules((current) => { const next = [...current]; next.splice(deleted.index, 0, deleted.rule); return next; }); setDeleted(null); setNotice("已恢复本页样例。"); }}>撤销删除</button>}</footer>
  </div>;
}
