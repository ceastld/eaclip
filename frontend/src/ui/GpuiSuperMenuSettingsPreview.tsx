import { useCallback, useEffect, useRef, useState, type Dispatch, type ReactNode, type SetStateAction } from "react";
import { isFileMenuSeparatorLine, moveFileMenuLine } from "../core/fileMenuPaths";
import { settingsSections, matchesSettingsLayout } from "./settingsLayout";
import { NextIcon } from "./GpuiAlignmentNextStage";
import { SettingsPreviewGroupHeading } from "./SettingsPreviewGroupHeading";
import { SuperMenuCategoryPicker } from "./SuperMenuCategoryPicker";
import { SUPER_MENU_SETTINGS_SECTIONS, type SettingsCopy, type SuperMenuField } from "./gpuiSuperMenuSettingsSamples";
import "./GpuiSuperMenuSettingsPreview.css";

export type SuperMenuPreviewValues = Record<string, boolean | number | string>;
export type SuperMenuAnchorRequest = { id: string; generation: number };
type Props = {
  language: "zh" | "en";
  query: string;
  anchorRequest: SuperMenuAnchorRequest;
  values: SuperMenuPreviewValues;
  folders: string[];
  onFolders: Dispatch<SetStateAction<string[]>>;
  onValue: (id: string, value: boolean | number | string) => void;
  onTrigger: () => void;
  onExplorer: () => void;
  onManageTextActions?: () => void;
};

export function matchesSuperMenuField(field: SuperMenuField, sectionLabel: SettingsCopy, query: string, language: "zh" | "en"): boolean {
  const index = language === "en" ? 1 : 0;
  return ["超级菜单", "Super menu", sectionLabel[index], field.label[index], field.id, field.description?.[index] ?? "",
    ...(field.options?.map((option) => option.label[index]) ?? [])].join(" ").toLocaleLowerCase().includes(query);
}

export function matchesSuperMenuFolders(query: string, language: "zh" | "en"): boolean {
  return ["Files", language === "en" ? "Super menu File menu Custom folders" : "超级菜单 文件菜单 自定义目录"].join(" ")
    .toLocaleLowerCase().includes(query);
}

function FolderActions({ label, children }: { label: string; children: ReactNode }): JSX.Element {
  return <details className="super-menu-preview-folder-more"
    onBlur={(event) => {
      if (!event.currentTarget.contains(event.relatedTarget)) event.currentTarget.open = false;
    }}
    onKeyDown={(event) => {
      if (event.key === "Escape" && event.currentTarget.open) {
        event.stopPropagation();
        event.currentTarget.open = false;
        event.currentTarget.querySelector("summary")?.focus();
      }
    }}
    onClick={(event) => {
      if (event.target instanceof HTMLElement && event.target.closest("button")) {
        event.currentTarget.open = false;
        event.currentTarget.querySelector("summary")?.focus();
      }
    }}>
    <summary aria-label={label} title={label}><span aria-hidden>⋯</span></summary>
    <div className="super-menu-preview-folder-menu">{children}</div>
  </details>;
}

export function GpuiSuperMenuSettingsPreview({ language, query, anchorRequest, values, folders, onFolders, onValue, onTrigger, onExplorer, onManageTextActions }: Props): JSX.Element {
  const copy = (value: SettingsCopy) => value[language === "en" ? 1 : 0];
  const [active, setActive] = useState("general");
  const [help, setHelp] = useState<string | null>(null);
  const navRef = useRef<HTMLElement>(null);
  const scrollRoot = useRef<HTMLDivElement>(null);
  const folderRows = useRef<HTMLDivElement>(null);
  const draggedFolder = useRef<number | null>(null);
  const sectionRefs = useRef(new Map<string, HTMLElement>());
  const linkRefs = useRef(new Map<string, HTMLAnchorElement>());
  const pending = useRef<{ id: string; top: number } | null>(null);
  const sections = SUPER_MENU_SETTINGS_SECTIONS.map((section) => ({ ...section,
    fields: section.fields.filter((field) => !query || matchesSuperMenuField(field, section.label, query, language)
      || matchesSettingsLayout(section.kind === "file-menu" ? "menu_file" : "menu_global", field.id, query, language === "en" ? 1 : 0))
  })).filter((section) => !query || section.fields.length > 0
    || (section.kind === "file-menu" && matchesSuperMenuFolders(query, language))
    || (section.kind === "text-actions" && copy(section.label).toLocaleLowerCase().includes(query)));

  const goTo = useCallback((id: string) => {
    const root = scrollRoot.current;
    const section = sectionRefs.current.get(id);
    if (!root || !section || query) return;
    const inset = parseFloat(getComputedStyle(root).paddingTop);
    const top = Math.max(0, Math.min(root.scrollHeight - root.clientHeight,
      root.scrollTop + section.getBoundingClientRect().top - root.getBoundingClientRect().top - inset));
    setActive(id);
    pending.current = Math.abs(root.scrollTop - top) > 1 ? { id, top } : null;
    root.scrollTo({ top, behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "instant" : "smooth" });
  }, [query, scrollRoot]);

  useEffect(() => {
    const root = scrollRoot.current;
    if (!root || query) return;
    let frame = 0;
    const update = () => {
      frame = 0;
      if (pending.current) {
        if (Math.abs(root.scrollTop - pending.current.top) > 2) return;
        // Keep the clicked section selected through the last animation frame.
        setActive(pending.current.id);
        pending.current = null;
        return;
      }
      const nodes = SUPER_MENU_SETTINGS_SECTIONS.map((section) => [section.id, sectionRefs.current.get(section.id)] as const)
        .filter((entry): entry is readonly [string, HTMLElement] => Boolean(entry[1]));
      const threshold = root.getBoundingClientRect().top + parseFloat(getComputedStyle(root).paddingTop) + 2;
      const atBottom = root.scrollTop > 0 && root.scrollTop + root.clientHeight >= root.scrollHeight - 2;
      const passed = nodes.filter(([, element]) => element.getBoundingClientRect().top <= threshold);
      const current = atBottom ? nodes[nodes.length - 1]?.[0] : passed[passed.length - 1]?.[0];
      setActive(current ?? nodes[0]?.[0] ?? "general");
    };
    const schedule = () => { if (!frame) frame = requestAnimationFrame(update); };
    const cancelJump = () => { pending.current = null; schedule(); };
    const endScroll = () => {
      if (pending.current) { const target = pending.current.id; pending.current = null; setActive(target); }
      else schedule();
    };
    const resize = new ResizeObserver(schedule);
    resize.observe(root);
    for (const section of sectionRefs.current.values()) resize.observe(section);
    root.addEventListener("scroll", schedule, { passive: true });
    root.addEventListener("scrollend", endScroll);
    root.addEventListener("wheel", cancelJump, { passive: true });
    root.addEventListener("touchstart", cancelJump, { passive: true });
    root.addEventListener("pointerdown", cancelJump, true);
    schedule();
    return () => {
      cancelAnimationFrame(frame); resize.disconnect(); pending.current = null;
      root.removeEventListener("scroll", schedule); root.removeEventListener("scrollend", endScroll);
      root.removeEventListener("wheel", cancelJump); root.removeEventListener("touchstart", cancelJump);
      root.removeEventListener("pointerdown", cancelJump, true);
    };
  }, [language, query, scrollRoot]);

  useEffect(() => {
    if (query) return;
    const frame = requestAnimationFrame(() => goTo(anchorRequest.id));
    return () => cancelAnimationFrame(frame);
  }, [anchorRequest, goTo, query]);

  useEffect(() => {
    const nav = navRef.current;
    const link = linkRefs.current.get(active);
    if (!nav || !link) return;
    const navRect = nav.getBoundingClientRect();
    const linkRect = link.getBoundingClientRect();
    const padding = parseFloat(getComputedStyle(nav).paddingLeft);
    if (linkRect.left < navRect.left + padding) nav.scrollLeft += linkRect.left - navRect.left - padding;
    else if (linkRect.right > navRect.right - padding) nav.scrollLeft += linkRect.right - navRect.right + padding;
  }, [active, language]);

  const renderField = (field: SuperMenuField) => <div className={`settings-preview-row super-menu-preview-row${field.kind === "choice" ? " has-choice" : ""}`} key={field.id}>
    <div className="settings-preview-field-title"><label htmlFor={`super-menu-${field.id}`}>{copy(field.label)}</label>
      {field.description && <button type="button" className="settings-preview-help" title={copy(field.description)}
        aria-label={`${copy(field.label)} ${copy(["说明", "Help"])}`} aria-expanded={help === field.id}
        onClick={() => setHelp(help === field.id ? null : field.id)}>?</button>}
    </div>
    {field.kind === "categories" ? <SuperMenuCategoryPicker language={language}
      value={String(values[field.id] ?? field.value)} onChange={(next) => onValue(field.id, next)} />
      : field.kind === "toggle" ? <button id={`super-menu-${field.id}`} type="button" role="switch" aria-label={copy(field.label)}
      aria-checked={Boolean(values[field.id] ?? field.value)} className={`settings-preview-switch${values[field.id] ?? field.value ? " is-on" : ""}`}
      onClick={() => onValue(field.id, !(values[field.id] ?? field.value))}><span /></button>
      : field.id === "CategoryBarMode" ? <div className="super-menu-bar-modes" role="group" aria-label={copy(field.label)}>
        {field.options?.map((option) => <button type="button" key={option.value}
          aria-pressed={(values[field.id] ?? field.value) === option.value}
          onClick={() => onValue(field.id, option.value)}>{copy(option.label)}</button>)}
      </div>
      : field.kind === "choice" ? <select id={`super-menu-${field.id}`} className="super-menu-preview-select"
        value={String(values[field.id] ?? field.value)} onChange={(event) => onValue(field.id, event.target.value)}>
        {field.options?.map((option) => <option key={option.value} value={option.value}>{copy(option.label)}</option>)}
      </select> : field.kind === "number" ? <input id={`super-menu-${field.id}`} className="settings-preview-number" type="number"
        value={Number(values[field.id] ?? field.value)} min={field.min} max={field.max} step={field.step}
        onChange={(event) => onValue(field.id, Number(event.target.value))} />
        : <input id={`super-menu-${field.id}`} className="super-menu-preview-text" type="text" value={String(values[field.id] ?? field.value)}
          onChange={(event) => onValue(field.id, event.target.value)} />}
    {field.description && help === field.id && <p className="settings-preview-field-help">{copy(field.description)}</p>}
  </div>;

  return <div className={`super-menu-preview${query ? " is-searching" : ""}`}>
    {!query && <nav className="super-menu-preview-sections" ref={navRef} aria-label={copy(["超级菜单分区", "Super menu sections"])}>
      {SUPER_MENU_SETTINGS_SECTIONS.map((section, index) => <a key={section.id} href={`#super-menu-section-${section.id}`}
        ref={(element) => { if (element) linkRefs.current.set(section.id, element); else linkRefs.current.delete(section.id); }}
        className={active === section.id ? "is-active" : ""} aria-current={active === section.id ? "location" : undefined}
        onClick={(event) => { event.preventDefault(); goTo(section.id); }} onKeyDown={(event) => {
          const targetIndex = event.key === "ArrowRight" ? (index + 1) % SUPER_MENU_SETTINGS_SECTIONS.length
            : event.key === "ArrowLeft" ? (index + SUPER_MENU_SETTINGS_SECTIONS.length - 1) % SUPER_MENU_SETTINGS_SECTIONS.length
              : event.key === "Home" ? 0 : event.key === "End" ? SUPER_MENU_SETTINGS_SECTIONS.length - 1 : -1;
          if (targetIndex >= 0) { event.preventDefault(); const id = SUPER_MENU_SETTINGS_SECTIONS[targetIndex].id; linkRefs.current.get(id)?.focus({ preventScroll: true }); goTo(id); }
        }}>{copy(section.label)}</a>)}
    </nav>}
    <div className="super-menu-preview-scroll" ref={scrollRoot}>
    {sections.map((section) => <section key={section.id} className="super-menu-preview-section" id={`super-menu-section-${section.id}`}
      ref={(element) => { if (element) sectionRefs.current.set(section.id, element); else sectionRefs.current.delete(section.id); }}>
      <SettingsPreviewGroupHeading page={query ? copy(["超级菜单", "Super menu"]) : undefined} group={copy(section.label)} language={language} />
      {section.id === "general" && !query && <div className="super-menu-preview-launch">
        <button type="button" disabled title={copy(["设计样例", "Design sample"])}>{copy(["打开超级菜单", "Open super menu"])}</button>
        <p>{copy(["在「快捷键与唤起」中修改超级菜单快捷键。", "Change the Super menu shortcut in Shortcuts."])} <button type="button" className="super-menu-preview-inline-link" onClick={onTrigger}>{copy(["快捷键与唤起", "Shortcuts"])}</button></p>
      </div>}
      {section.kind === "file-menu" && (!query || matchesSuperMenuFolders(query, language)) && <div className="super-menu-preview-folders settings-preview-card">
        <div className="super-menu-preview-folder-heading">
          <h3>{copy(["自定义目录", "Custom folders"])}</h3>
          <div className="super-menu-preview-folder-actions">
            <button type="button" disabled title={copy(["设计样例", "Design sample"])}>{copy(["选择文件夹…", "Choose folders…"])}</button>
            <FolderActions label={copy(["目录列表操作", "Folder list actions"])}>
              <button type="button" onClick={() => onFolders((current) => [...current, "---"])}>{copy(["插入分隔线", "Insert separator"])}</button>
              <button type="button" onClick={() => {
                onFolders((current) => [...current, ""]);
                requestAnimationFrame(() => folderRows.current?.querySelector<HTMLInputElement>(".super-menu-preview-folder-row:last-child input")?.focus());
              }}>{copy(["手动输入路径", "Enter path manually"])}</button>
            </FolderActions>
          </div>
        </div>
        {folders.length === 0 && <p className="super-menu-preview-muted">{copy(["暂无自定义目录", "No custom folders"])}</p>}
        <div ref={folderRows}>
          {folders.map((path, index) => <div className="super-menu-preview-folder-row" key={index}
            onDragOver={(event) => {
              if (draggedFolder.current !== null) event.preventDefault();
            }} onDrop={(event) => {
              const source = draggedFolder.current;
              if (source === null) return;
              event.preventDefault();
              draggedFolder.current = null;
              const row = event.currentTarget.getBoundingClientRect();
              const insertAt = event.clientY >= row.top + row.height / 2 ? index + 1 : index;
              const destination = source < insertAt ? insertAt - 1 : insertAt;
              onFolders((current) => moveFileMenuLine(current, source, destination - source));
            }}>
            <span className="super-menu-preview-folder-grip" draggable title={copy(["拖动排序", "Drag to reorder"])} aria-hidden
              onDragStart={(event) => {
                draggedFolder.current = index;
                event.dataTransfer.effectAllowed = "move";
                event.dataTransfer.setData("text/plain", "");
              }} onDragEnd={() => { draggedFolder.current = null; }}>⠿</span>
            {isFileMenuSeparatorLine(path)
              ? <span className="super-menu-preview-folder-divider">{copy(["分隔线", "Separator"])}</span>
              : <input value={path} title={path} aria-label={`${copy(["目录路径", "Folder path"])} ${index + 1}`} placeholder={copy(["输入目录路径", "Enter a folder path"])}
                  onChange={(event) => onFolders((current) => current.map((value, i) => i === index ? event.target.value : value))} />}
            <FolderActions label={`${copy(["条目操作", "Entry actions"])} ${index + 1}`}>
              {index > 0 && <button type="button" onClick={() => onFolders((current) => moveFileMenuLine(current, index, -1))}>{copy(["上移", "Move up"])}</button>}
              {index + 1 < folders.length && <button type="button" onClick={() => onFolders((current) => moveFileMenuLine(current, index, 1))}>{copy(["下移", "Move down"])}</button>}
              <button type="button" onClick={() => onFolders((current) => current.filter((_, i) => i !== index))}>{copy(["删除", "Remove"])}</button>
            </FolderActions>
          </div>)}
        </div>
      </div>}
      {settingsSections(section.kind === "file-menu" ? "menu_file" : "menu_global", section.fields, (field) => field.id,
        language === "en" ? 1 : 0).groups.map(({ title, hint, anchor, items }) =>
        hint && !query ? <div key={title} className="settings-preview-card hub-details">
          <details><summary>{title}<small>{hint}</small></summary>{items.map(renderField)}</details>
        </div> : <div key={title}>
          {!anchor && <SettingsPreviewGroupHeading group={title} language={language} />}
          <div className="settings-preview-card">{items.map(renderField)}</div>
        </div>)}
      {section.kind === "file-menu" && !query && <div>
        <button type="button" className="super-menu-preview-inline-link" onClick={onExplorer}>
          {copy(["资源管理器 · 历史记录与排除目录", "Explorer · History and excluded folders"])} <NextIcon name="chevron-right" size={12} />
        </button>
      </div>}
      {section.kind === "text-actions" && <div className="settings-preview-card super-menu-preview-text-actions">
        <p>{copy(["管理超级菜单中使用的替换、正则和其他文本处理动作。", "Manage replacement, regular expression and other text actions used in the super menu."])}</p>
        <button type="button" disabled={!onManageTextActions} onClick={onManageTextActions}>{copy(["管理文本操作", "Edit text actions"])}<NextIcon name="chevron-right" size={12} /></button>
      </div>}
    </section>)}
    {sections.length === 0 && <p className="settings-preview-empty">{copy(["没有匹配的设置", "No matching settings"])}</p>}
    </div>
  </div>;
}
