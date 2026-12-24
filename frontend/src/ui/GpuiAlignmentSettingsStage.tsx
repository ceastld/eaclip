import { useEffect, useRef, useState, type CSSProperties } from "react";
import tokens from "../../../ui-design/clip-main.tokens.json";
import { NextIcon, type NextIconName } from "./GpuiAlignmentNextStage";
import { GpuiSuperMenuSettingsPreview, matchesSuperMenuField, matchesSuperMenuFolders, type SuperMenuAnchorRequest, type SuperMenuPreviewValues } from "./GpuiSuperMenuSettingsPreview";
import { SUPER_MENU_SETTINGS_SECTIONS } from "./gpuiSuperMenuSettingsSamples";
import { GpuiDeviceSyncSettingsPreview } from "./GpuiDeviceSyncSettingsPreview";
import { createDeviceSyncSettingsPreviewState } from "./deviceSyncSettingsPreviewModel";
import { GpuiUpdateSettingsPreview } from "./GpuiUpdateSettingsPreview";
import { SettingsPreviewGroupHeading } from "./SettingsPreviewGroupHeading";
import "./GpuiAlignmentSettingsStage.css";
import { GpuiSettingsSegments } from "./GpuiSettingsSegments";
import { hideModeChoices, pasteModeChoices } from "./gpuiSettingsChoices";

type Language = "zh" | "en";
type Copy = readonly [string, string];
type Field = { id: string; label: Copy; group?: Copy; description?: Copy; kind: "toggle" | "number" | "choice"; value: boolean | number | string; min?: number; max?: number };
type Page = { id: string; label: Copy; icon: NextIconName; group: Copy; fields: Field[] };

// Static schema labels and invented values only. No host connection or settings writes.
const PAGES: Page[] = [
  { id: "global", label: ["全局", "Global"], icon: "sliders", group: ["系统", "System"], fields: [
    { id: "startup", label: ["开机启动", "Start at login"], kind: "toggle", value: true },
    { id: "admin", label: ["管理员运行", "Run as admin"], kind: "toggle", value: false }
  ] },
  { id: "trigger", label: ["触发", "Triggers"], icon: "filter", group: ["触发", "Triggers"], fields: [] },
  { id: "quickPaste", label: ["便捷粘贴", "Quick paste"], icon: "paste", group: ["选择记忆", "Selection memory"], fields: [
    { id: "ListLimit", label: ["非置顶条数", "Unpinned items"], group: ["常规", "General"], kind: "number", value: 25, min: 3, max: 50,
      description: ["便捷粘贴中显示的最近条目数，置顶条目不计入此上限。", "Recent items shown in quick paste, excluding pinned items."] },
    { id: "RememberSelection", label: ["记忆选中项", "Remember selection"], kind: "toggle", value: true,
      description: ["在记忆有效期内再次打开便捷粘贴时恢复选择；成功粘贴后从下一项开始，取消后保留当前项。关闭后每次从第一项开始。", "Restore the selection when reopening quick paste within the memory duration. A successful paste advances to the next item; canceling keeps the current item. When off, always start at the first item."] },
    { id: "SelectionMemorySeconds", label: ["记忆有效期（秒）", "Remember for (s)"], kind: "number", value: 3, min: 0, max: 300,
      description: ["便捷粘贴在此秒数内再次打开时保留选中项；超时后回到第一项。", "Keep the selection when reopening quick paste within this many seconds; after that, return to the first item."] }
  ] },
  { id: "clip", label: ["剪贴板", "Clipboard"], icon: "clipboard", group: ["控制", "Behavior"], fields: [
    { id: "DismissBehavior", label: ["隐藏方式", "Hide mode"], kind: "choice", value: "hide" },
    { id: "ClipListExecuteMode", label: ["粘贴方式", "Paste on"], kind: "choice", value: 1 },
    { id: "EnableNoFocusMode", label: ["无焦点模式", "Keep app focus"], kind: "toggle", value: true,
      description: ["开启时剪贴板窗口不抢焦点即可输入；关闭后打开窗口会激活并聚焦搜索框。", "Allow typing without taking focus. When off, opening the window activates it and focuses search."] },
    { id: "AutoScrollToTop", label: ["自动回到顶部", "Auto-return to top"], kind: "toggle", value: false,
      description: ["隐藏后再次打开时回到顶部并清除上次选中，回车即执行第一项。固定、折叠、贴边或切到收藏时，列表无键盘、点击或滚动操作达到闲置时间后回到顶部；指针停在窗口上、窗口激活、编辑或弹层打开时不回顶。不清除搜索和筛选。", "When reopened after hiding, return to the top and clear the last selection, so Enter runs the first item. While pinned, folded, edge-hidden or showing favorites, return after no list keyboard, click or scroll activity for the idle time; never while the pointer is over the window, it is active, editing or a popup is open. Search and filters are kept."] },
    { id: "AutoScrollToTopIdleSeconds", label: ["闲置时间（秒）", "Idle time (s)"], kind: "number", value: 60, min: 1, max: 86400,
      description: ["固定、折叠、贴边或切到收藏时的闲置时间；隐藏后再次打开不受此限制。范围为 1–86400 秒。", "Idle time while pinned, folded, edge-hidden or showing favorites; reopening after hiding always returns. Range: 1–86400 seconds."] }
  ] },
  { id: "deviceSync", label: ["设备同步", "Device sync"], icon: "desktop", group: ["设备同步", "Device sync"], fields: [
    { id: "deviceSync.enabled", label: ["剪贴板同步", "Clipboard sync"], kind: "toggle", value: true,
      description: ["配对后自动同步文本和图片。", "Automatically sync text and images after pairing."] },
    { id: "deviceSync.textEnabled", label: ["文本", "Text"], kind: "toggle", value: true },
    { id: "deviceSync.imageEnabled", label: ["图片", "Images"], kind: "toggle", value: true }
  ] },
  { id: "panel", label: ["收藏夹", "Favorites"], icon: "star", group: ["收藏夹", "Favorites"], fields: [] },
  { id: "menu_global", label: ["超级菜单", "Super menu"], icon: "list", group: ["超级菜单", "Super menu"], fields: [] },
  { id: "user", label: ["资源管理器", "Explorer"], icon: "folder-open", group: ["历史记录", "History"], fields: [
    { id: "record", label: ["记录资源管理器历史", "Record folder history"], kind: "toggle", value: true,
      description: ["关闭文件夹窗口或标签页后记录该目录；修改立即生效。关闭后停止新增，已有记录仍可在「重开」菜单中使用。", "Record folders when their File Explorer window or tab closes. Changes apply immediately. Turning this off stops new records while keeping existing history available in Reopen."] },
    { id: "limit", label: ["历史记录上限", "History limit"], kind: "number", value: 200,
      description: ["最多保存的目录数，重复目录更新到最近位置。调小后不会立即删除已有历史，下一次记录目录时清理超出部分。", "Maximum saved folders. Repeated folders move to the most recent position. Reducing the limit keeps existing history until the next folder is recorded."] },
    { id: "reopen", label: ["重开菜单显示数量", "Folders in Reopen"], kind: "number", value: 10,
      description: ["「重开」菜单最多显示的最近关闭目录数，不包含当前已打开的目录，且不超过历史记录上限。", "Maximum recently closed folders shown in Reopen, excluding folders that are currently open. Cannot exceed the history limit."] }
  ] },
  { id: "menu_file", label: ["文件菜单", "File menu"], icon: "file", group: ["文件菜单", "File menu"], fields: [] },
  { id: "dataLocation", label: ["数据管理", "Data"], icon: "folder-open", group: ["数据管理", "Data"], fields: [] },
  { id: "about", label: ["关于与更新", "Updates"], icon: "refresh", group: ["关于与更新", "Updates"], fields: [] }
];

export function GpuiAlignmentSettingsStage({ language, initialPage = "user", initialQuery = "", updateAvailable = false }: { language: Language; initialPage?: string; initialQuery?: string; updateAvailable?: boolean }): JSX.Element {
  const copy = (value: Copy) => value[language === "en" ? 1 : 0];
  const [selected, setSelected] = useState(initialQuery.trim() ? "all" : initialPage === "menu_file" ? "menu_global" : PAGES.some((page) => page.id === initialPage) ? initialPage : "user");
  const [menuAnchorRequest, setMenuAnchorRequest] = useState<SuperMenuAnchorRequest>({ id: initialPage === "menu_file" ? "files" : "general", generation: 0 });
  const [query, setQuery] = useState(initialQuery);
  const [values, setValues] = useState<SuperMenuPreviewValues>({});
  const [deviceSync, setDeviceSync] = useState(createDeviceSyncSettingsPreviewState);
  const [folders, setFolders] = useState(["D:\\Work\\Projects", "D:\\Work\\References"]);
  const [help, setHelp] = useState<string | null>(null);
  const searchRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const selectedBeforeSearch = useRef(initialPage === "menu_file" ? "menu_global" : PAGES.some((page) => page.id === initialPage) ? initialPage : "user");
  const openPage = (id: string) => {
    setSelected(id === "menu_file" ? "menu_global" : id);
    setHelp(null);
    if (id === "menu_file" || id === "menu_global") setMenuAnchorRequest((current) => ({
      id: id === "menu_file" ? "files" : "general", generation: current.generation + 1
    }));
  };
  useEffect(() => {
    if (PAGES.some((page) => page.id === initialPage)) {
      selectedBeforeSearch.current = initialPage === "menu_file" ? "menu_global" : initialPage;
      if (!initialQuery.trim()) openPage(initialPage);
    }
  }, [initialPage]);
  useEffect(() => {
    const blurOutside = (event: PointerEvent) => {
      if (event.button === 0 && document.activeElement === inputRef.current
        && event.target instanceof Node && !searchRef.current?.contains(event.target)) inputRef.current?.blur();
    };
    document.addEventListener("pointerdown", blurOutside, true);
    return () => document.removeEventListener("pointerdown", blurOutside, true);
  }, []);

  const needle = query.trim().toLocaleLowerCase();
  const updateQuery = (value: string) => {
    const nextNeedle = value.trim();
    if (!needle && nextNeedle) { selectedBeforeSearch.current = selected; setSelected("all"); }
    if (needle && !nextNeedle) setSelected(selectedBeforeSearch.current);
    setQuery(value);
  };
  const match = (page: Page, field: Field) => [page.id === "user" ? copy(["超级菜单", "Super menu"]) : "", copy(page.label), copy(field.group ?? page.group), copy(field.label), field.id,
    field.description ? copy(field.description) : ""].join(" ").toLocaleLowerCase().includes(needle);
  const menuCount = Number(matchesSuperMenuFolders(needle, language)) + SUPER_MENU_SETTINGS_SECTIONS.reduce((count, section) => count
    + section.fields.filter((field) => matchesSuperMenuField(field, section.label, needle, language)).length
    + (section.kind === "text-actions" && copy(section.label).toLocaleLowerCase().includes(needle) ? 1 : 0), 0);
  const counts = new Map(PAGES.map((page) => [page.id, page.id === "about"
    ? Number(!needle || "关于与更新 版本 安装位置 数据目录 检查更新 下载 重试 about version install data folder check updates download retry".includes(needle))
    : page.id === "menu_global" ? menuCount : page.fields.filter((field) => match(page, field)).length]));
  const total = [...counts.values()].reduce((sum, value) => sum + value, 0);
  const showMenuChildren = !needle && (selected === "user" || selected === "menu_global");
  const visible = PAGES.filter((page) => selected === "all" || page.id === selected || (needle && selected === "menu_global" && page.id === "user"))
    .filter((page) => !needle || selected !== "all" || (counts.get(page.id) ?? 0) > 0)
    .map((page) => ({ ...page, fields: page.fields.filter((field) => !needle || match(page, field)) }));
  const fieldGroups = (page: Page) => {
    const groups = new Map<string, { label: Copy; fields: Field[] }>();
    for (const field of page.fields) {
      const label = field.group ?? page.group;
      const group = groups.get(label[0]) ?? { label, fields: [] };
      group.fields.push(field);
      groups.set(label[0], group);
    }
    return [...groups.values()];
  };
  const style = Object.fromEntries(Object.entries(tokens.settingsNavigationProposal).map(([key, value]) => {
    const unit = key.endsWith("Ms") ? "ms" : key.endsWith("Chars") ? "em" : key.endsWith("Percent") ? "%"
      : key.endsWith("Opacity") || key.endsWith("LineHeight") ? "" : "px";
    return [`--settings-preview-${key}`, `${value}${unit}`];
  })) as CSSProperties;

  const navigation = (id: string, label: string, icon: NextIconName, count: number) => <button
    type="button" key={id} className={`settings-preview-nav-item${selected === id ? " is-active" : ""}${id === "user" ? " settings-preview-nav-child" : ""}`}
    aria-expanded={id === "menu_global" ? showMenuChildren : undefined}
    aria-current={selected === id ? "page" : undefined} title={label}
    onClick={() => openPage(id)}>
    <NextIcon name={icon} />
    <span className="settings-preview-nav-label" data-label={label}><span>{label}</span></span>
    <span className={`settings-preview-count${needle ? " is-visible" : ""}`}>{count}</span>
  </button>;

  return <section className="gpui-align-stage settings-preview" style={style} lang={language === "en" ? "en" : "zh-CN"}
    data-gpui-alignment-stage aria-label={copy(["设置设计预览", "Settings design preview"])}>
    <header className="settings-preview-caption">
      <div className="settings-preview-title">{copy(["设置", "Settings"])}</div>
      <div className="settings-preview-toolbar">
        <div ref={searchRef} className="settings-preview-search" onClick={() => inputRef.current?.focus()}>
          <NextIcon name="search" size={14} />
          <input ref={inputRef} type="text" value={query} aria-label={copy(["搜索设置", "Search settings"])}
            placeholder={copy(["搜索设置", "Search settings"])} onChange={(event) => updateQuery(event.target.value)} />
          <button type="button" className={!query ? "is-hidden" : ""} tabIndex={query ? 0 : -1}
            aria-label={copy(["清除搜索", "Clear search"])} onClick={(event) => {
              event.stopPropagation(); updateQuery(""); inputRef.current?.focus();
            }}><NextIcon name="close" size={12} /></button>
        </div>
        <span className="settings-preview-drag" />
        <button type="button" className="settings-preview-close" aria-label={copy(["关闭", "Close"])}><NextIcon name="close" /></button>
      </div>
    </header>
    <aside className="settings-preview-sidebar">
      <nav aria-label={copy(["设置分类", "Settings categories"])}>
        {needle && navigation("all", copy(["全部结果", "All results"]), "search", total)}
        {PAGES.filter(page => page.id !== "menu_file" && (page.id !== "user" || showMenuChildren))
          .map(page => navigation(page.id, copy(page.label), page.icon,
            (counts.get(page.id) ?? 0) + (page.id === "menu_global" ? counts.get("user") ?? 0 : 0)))}
      </nav>
    </aside>
    <main className="settings-preview-body">
      {visible.length === 0 && <p className="settings-preview-empty">{copy(["没有匹配的设置", "No matching settings"])}</p>}
      {visible.map((page) => page.id === "about" ? <GpuiUpdateSettingsPreview key={page.id} language={language} initialAvailable={updateAvailable} />
        : page.id === "deviceSync" ? <GpuiDeviceSyncSettingsPreview key={page.id} language={language}
        value={deviceSync} onChange={setDeviceSync} />
        : page.id === "menu_global" ? <GpuiSuperMenuSettingsPreview key={page.id} language={language}
        query={needle} anchorRequest={menuAnchorRequest} values={values}
        folders={folders} onFolders={setFolders} onExplorer={() => openPage("user")}
        onValue={(id, value) => setValues((current) => ({ ...current, [id]: value }))} onTrigger={() => openPage("trigger")} />
        : <section className="settings-preview-group" key={page.id}>
        {page.id === "user" && !needle && <nav className="main-hub-breadcrumb" aria-label={copy(["设置位置", "Settings location"])}>
          <button type="button" onClick={() => openPage("menu_file")}>{copy(["超级菜单", "Super menu"])}</button>
          <NextIcon name="chevron-right" size={12} /><span>{copy(page.label)}</span>
        </nav>}
        {page.fields.length > 0 ? fieldGroups(page).map((group) => <section className="settings-preview-field-group" key={group.label[0]}>
        <SettingsPreviewGroupHeading page={needle ? copy(page.label) : undefined} group={copy(group.label)} language={language} />
        <div className="settings-preview-card">{group.fields.map((field) => <div className="settings-preview-row" key={field.id}>
          <div className="settings-preview-field-title"><label htmlFor={`settings-preview-${field.id}`}>{copy(field.label)}</label>
            {field.description && <button type="button" className="settings-preview-help" aria-label={`${copy(field.label)} ${copy(["说明", "Help"])}`}
              aria-expanded={help === field.id} onClick={() => setHelp(help === field.id ? null : field.id)} title={copy(field.description)}>?</button>}
          </div>
          {field.kind === "toggle" ? <button id={`settings-preview-${field.id}`} type="button" role="switch"
            aria-label={copy(field.label)} aria-checked={Boolean(values[field.id] ?? field.value)}
            className={`settings-preview-switch${values[field.id] ?? field.value ? " is-on" : ""}`}
            onClick={() => setValues((current) => ({ ...current, [field.id]: !(current[field.id] ?? field.value) }))}><span /></button>
            : field.kind === "choice" ? <GpuiSettingsSegments label={copy(field.label)}
              value={(values[field.id] ?? field.value) as string | number}
              options={field.id === "DismissBehavior" ? hideModeChoices(language === "en") : pasteModeChoices(language === "en")}
              onChange={(value) => setValues((current) => ({ ...current, [field.id]: value }))} />
            : <input id={`settings-preview-${field.id}`} className="settings-preview-number" type="number" min={field.min ?? 1} max={field.max ?? (field.id === "limit" ? 2000 : 100)}
              value={Number(values[field.id] ?? field.value)} onChange={(event) => setValues((current) => ({ ...current, [field.id]: Number(event.target.value) }))} />}
          {help === field.id && field.description && <p className="settings-preview-field-help">{copy(field.description)}</p>}
        </div>)}</div></section>) : <><h2>{copy(page.group)}</h2><p className="settings-preview-empty">{copy(needle ? ["没有匹配的设置", "No matching settings"]
          : ["此预览仅展示导航；其它分类提供固定设置样例。", "This preview shows navigation; other categories include sample settings."])}</p></>}
        {page.id === "user" && !needle && <section className="settings-preview-intro">
          <h2>{copy(["文件夹跳转与重开", "Browse & reopen folders"])}</h2>
          <p>{copy(["关闭文件夹后，可在「重开」菜单快速找回。选择目录可跳转当前资源管理器或打开 / 另存为窗口。", "Find recently closed folders in Reopen. Select a folder to navigate the current File Explorer or Open / Save As dialog."])}</p>
          <button type="button" onClick={() => openPage("menu_file")}>{copy(["文件菜单设置", "File menu settings"])}<NextIcon name="chevron-right" size={12} /></button>
        </section>}
      </section>)}
    </main>
    <footer className="settings-preview-footer"><span className="settings-preview-saved">{visible.some((page) => page.id === "deviceSync" || page.id === "about")
      ? copy(["设计预览 · 不更改实际配置", "Design preview · no real settings changed"]) : copy(["已保存", "Saved"])}</span>
      <span /> <button type="button" disabled>{copy(["撤销", "Undo"])}</button><button type="button">{copy(["帮助", "Help"])}</button>
    </footer>
  </section>;
}
