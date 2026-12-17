import { useState, type ReactNode } from "react";
import { NextIcon } from "./GpuiAlignmentNextStage";
import { ALL_CATEGORIES, SuperMenuCategoryPicker, type MenuCategoryId } from "./SuperMenuCategoryPicker";
import "./GpuiAlignmentSuperMenuSettings.css";

// In-menu settings proposal (2026-10-23). The trailing "设置" row was a WPF
// menu limitation; settings now open from a gear beside the category bar and
// apply live to the menu next to them. Fields and ranges mirror
// `extra_settings::menu_global_fields` / `file_menu_fields`; only pointer
// controls (switch, stepper, segmented) so the NoActivate menu needs no focus.
// Text fields (file filter) stay in the main settings window.

export type SuperMenuSettings = {
  visibleCategories: string;
  categoryBarMode: "auto" | "labels" | "icons";
  menuFontSize: number;
  menuMaxWidth: number;
  maxSingleLoadCount: number;
  showMenuLocation: "NA" | "CenterScreen" | "MouseAround" | "MouseRightBottom";
  quickLoadSubmenu: boolean;
  grouping: boolean;
  showWindowThumbnail: boolean;
  showAdderMenuItem: boolean;
  showWindowMenuItem: boolean;
  expandWindowMenu: boolean;
  showBookMarksMenu: boolean;
  expandOpenedFolder: boolean;
  showType: "dir_file" | "dir" | "file";
  fileSortType: "NA" | "name" | "createTime" | "accessTime" | "editTime";
  showExtension: boolean;
  showHiddenFiles: boolean;
  splitDirAndFile: boolean;
  preferInternalBrowser: boolean;
  /** `browser/profile` of the one source the 书签 category shows (2026-10-30). */
  bookmarkSource: string;
};

export const DEFAULT_SUPER_MENU_SETTINGS: SuperMenuSettings = {
  visibleCategories: ALL_CATEGORIES,
  categoryBarMode: "auto",
  menuFontSize: 12,
  menuMaxWidth: 300,
  maxSingleLoadCount: 15,
  showMenuLocation: "NA",
  quickLoadSubmenu: false,
  grouping: false,
  showWindowThumbnail: false,
  showAdderMenuItem: true,
  showWindowMenuItem: true,
  expandWindowMenu: true,
  showBookMarksMenu: false,
  expandOpenedFolder: false,
  showType: "dir_file",
  fileSortType: "NA",
  showExtension: true,
  showHiddenFiles: false,
  splitDirAndFile: true,
  preferInternalBrowser: false,
  bookmarkSource: "msedge/Default"
};

// 2026-10-30 proposal: the 书签 category listed every browser and profile as
// root folders (browser › profile › 书签栏 before any link). It now shows one
// source; this panel switches it without opening the settings window.
// Fixture only: the native side discovers Default and Profile * per browser.
export type BookmarkSourceSample = { browser: string; name: string; mark: string; tint: string; profiles: { id: string; label: string; count: number }[] };
export const BOOKMARK_SOURCES: BookmarkSourceSample[] = [
  { browser: "msedge", name: "Microsoft Edge", mark: "E", tint: "#0c8ce9", profiles: [{ id: "Default", label: "Default", count: 128 }] },
  { browser: "chrome", name: "Google Chrome", mark: "C", tint: "#e8453c", profiles: [{ id: "Default", label: "Default", count: 64 }, { id: "Profile 1", label: "Profile 1", count: 12 }] }
];

export function bookmarkSourceParts(source: string): [string, string] {
  const at = source.indexOf("/");
  return at < 0 ? [source, ""] : [source.slice(0, at), source.slice(at + 1)];
}

const CATEGORY_LABEL: Record<MenuCategoryId, string> = { window: "窗口", file: "文件", favor: "收藏", bookmarks: "书签", text: "文本", clipboard: "剪贴板" };

/** Categories with their own section; the rest only show 通用. */
export function hasCategorySettings(category: MenuCategoryId): boolean {
  return category !== "clipboard";
}

type Change = <K extends keyof SuperMenuSettings>(key: K, value: SuperMenuSettings[K]) => void;

function Switch({ on, disabled, onChange, label }: { on: boolean; disabled?: boolean; onChange: (on: boolean) => void; label: string }): JSX.Element {
  return <button type="button" role="switch" aria-checked={on} aria-label={label} disabled={disabled} className={`sms-switch${on ? " is-on" : ""}`}
    onMouseDown={(event) => event.preventDefault()} onClick={() => onChange(!on)}><span /></button>;
}

function Stepper({ value, min, max, step, unit, onChange, label }: { value: number; min: number; max: number; step: number; unit?: string; onChange: (value: number) => void; label: string }): JSX.Element {
  return <span className="sms-stepper" role="group" aria-label={label}>
    <button type="button" aria-label={`减小${label}`} disabled={value <= min} onMouseDown={(event) => event.preventDefault()} onClick={() => onChange(Math.max(min, value - step))}>−</button>
    <output>{value}{unit}</output>
    <button type="button" aria-label={`增大${label}`} disabled={value >= max} onMouseDown={(event) => event.preventDefault()} onClick={() => onChange(Math.min(max, value + step))}>+</button>
  </span>;
}

function Segmented<T extends string>({ value, options, onChange, label }: { value: T; options: [T, string][]; onChange: (value: T) => void; label: string }): JSX.Element {
  return <span className="sms-segmented" role="radiogroup" aria-label={label}>
    {options.map(([id, text]) => <button type="button" role="radio" key={id} aria-checked={value === id} className={value === id ? "is-active" : ""}
      onMouseDown={(event) => event.preventDefault()} onClick={() => onChange(id)}>{text}</button>)}
  </span>;
}

function Row({ label, hint, children, stacked, disabled }: { label: string; hint?: string; children: ReactNode; stacked?: boolean; disabled?: boolean }): JSX.Element {
  return <div className={`sms-row${stacked ? " is-stacked" : ""}${disabled ? " is-disabled" : ""}`}>
    <span className="sms-label"><span>{label}</span>{hint && <small>{hint}</small>}</span>
    {children}
  </div>;
}

function LinkRow({ label, value, onClick }: { label: string; value?: string; onClick: () => void }): JSX.Element {
  return <button type="button" className="sms-row sms-link" onMouseDown={(event) => event.preventDefault()} onClick={onClick}>
    <span className="sms-label"><span>{label}</span></span>{value && <span className="sms-value">{value}</span>}<NextIcon name="chevron-right" size={12} />
  </button>;
}

function categorySection(category: MenuCategoryId, s: SuperMenuSettings, set: Change, onLink: (target: "dirs" | "textActions" | "bookmarkInstall") => void): ReactNode {
  switch (category) {
    case "window":
      return <>
        <Row label="按进程分组" hint="同一应用的多个窗口合为一组"><Switch label="按进程分组" on={s.grouping} onChange={(on) => set("grouping", on)} /></Row>
        <Row label="悬停显示窗口缩略图" hint="在操作菜单顶部显示小图；Alt+Tab 已有大预览"><Switch label="悬停显示窗口缩略图" on={s.showWindowThumbnail} onChange={(on) => set("showWindowThumbnail", on)} /></Row>
      </>;
    case "file":
      return <>
        <Row label="在超级菜单中打开文件夹" hint="普通目录优先在这里浏览；打开／另存为对话框仍优先定位"><Switch label="在超级菜单中打开文件夹" on={s.preferInternalBrowser} onChange={(on) => set("preferInternalBrowser", on)} /></Row>
        <Row label="显示内容" stacked><Segmented label="显示内容" value={s.showType} onChange={(value) => set("showType", value)} options={[["dir_file", "文件和文件夹"], ["dir", "只文件夹"], ["file", "只文件"]]} /></Row>
        <Row label="排序" stacked><Segmented label="排序" value={s.fileSortType} onChange={(value) => set("fileSortType", value)} options={[["NA", "默认"], ["name", "名称"], ["createTime", "创建"], ["accessTime", "访问"], ["editTime", "修改"]]} /></Row>
        <Row label="文件夹和文件分开显示"><Switch label="文件夹和文件分开显示" on={s.splitDirAndFile} onChange={(on) => set("splitDirAndFile", on)} /></Row>
        <Row label="显示扩展名"><Switch label="显示扩展名" on={s.showExtension} onChange={(on) => set("showExtension", on)} /></Row>
        <Row label="显示隐藏文件"><Switch label="显示隐藏文件" on={s.showHiddenFiles} onChange={(on) => set("showHiddenFiles", on)} /></Row>
        <Row label="直接展开打开的文件夹" hint="关闭时收进「打开的文件夹」子菜单"><Switch label="直接展开打开的文件夹" on={s.expandOpenedFolder} onChange={(on) => set("expandOpenedFolder", on)} /></Row>
        <div className="sms-separator" />
        <LinkRow label="自定义目录" value="3 个" onClick={() => onLink("dirs")} />
      </>;
    case "favor":
      return <>
        <Row label="显示「添加选中」"><Switch label="显示添加选中" on={s.showAdderMenuItem} onChange={(on) => set("showAdderMenuItem", on)} /></Row>
        <Row label="显示窗口菜单"><Switch label="显示窗口菜单" on={s.showWindowMenuItem} onChange={(on) => set("showWindowMenuItem", on)} /></Row>
        <Row label="直接展开窗口列表" hint="关闭时收进「窗口管理」子菜单" disabled={!s.showWindowMenuItem}>
          <Switch label="直接展开窗口列表" on={s.expandWindowMenu} disabled={!s.showWindowMenuItem} onChange={(on) => set("expandWindowMenu", on)} /></Row>
        <Row label="在收藏中显示书签"><Switch label="在收藏中显示书签" on={s.showBookMarksMenu} onChange={(on) => set("showBookMarksMenu", on)} /></Row>
      </>;
    case "bookmarks": {
      const [browser, profile] = bookmarkSourceParts(s.bookmarkSource);
      return <>
        <div className="sms-caption">书签来源</div>
        <div className="sms-sources" role="radiogroup" aria-label="书签来源">
          {BOOKMARK_SOURCES.map((source) => {
            const active = source.browser === browser;
            const current = source.profiles.find((item) => item.id === profile) ?? source.profiles[0];
            return <div key={source.browser} className={`sms-source${active ? " is-active" : ""}`}>
              <button type="button" role="radio" aria-checked={active} className="sms-source-main" onMouseDown={(event) => event.preventDefault()}
                onClick={() => set("bookmarkSource", `${source.browser}/${active ? current.id : source.profiles[0].id}`)}>
                <span className="sms-source-mark" style={{ background: source.tint }}>{source.mark}</span>
                <span className="sms-label"><span>{source.name}</span><small>{source.profiles.length > 1 ? `${source.profiles.length} 个配置` : current.label} · {active ? current.count : source.profiles.reduce((sum, item) => sum + item.count, 0)} 个书签</small></span>
                <span className="sms-radio" aria-hidden />
              </button>
              {active && source.profiles.length > 1 && <div className="sms-source-profiles">
                <Segmented label={`${source.name} 配置`} value={current.id} onChange={(id) => set("bookmarkSource", `${source.browser}/${id}`)}
                  options={source.profiles.map((item) => [item.id, item.label] as [string, string])} />
              </div>}
            </div>;
          })}
        </div>
        <div className="sms-separator" />
        <Row label="在收藏中也显示书签" hint="收藏分类末尾附加当前来源的书签"><Switch label="在收藏中也显示书签" on={s.showBookMarksMenu} onChange={(on) => set("showBookMarksMenu", on)} /></Row>
        <LinkRow label="扩展安装指南" value="" onClick={() => onLink("bookmarkInstall")} />
      </>;
    }
    case "text":
      return <LinkRow label="管理文本操作" value="规则、分组与常用" onClick={() => onLink("textActions")} />;
    default:
      return null;
  }
}

export function SuperMenuSettingsPanel({ category, settings, onChange, onClose, onLink, onOpenAll, style }: {
  category: MenuCategoryId;
  settings: SuperMenuSettings;
  onChange: Change;
  onClose: () => void;
  onLink: (target: "dirs" | "textActions" | "bookmarkInstall") => void;
  onOpenAll: () => void;
  style?: React.CSSProperties;
}): JSX.Element {
  const ownSection = hasCategorySettings(category);
  const [tab, setTab] = useState<"category" | "general">(ownSection ? "category" : "general");
  const active = ownSection ? tab : "general";
  const s = settings;
  return <div className="sms-panel" role="dialog" aria-label="超级菜单设置" style={style} onPointerDown={(event) => event.stopPropagation()}>
    <div className="sms-head">
      {ownSection ? <span className="sms-tabs" role="tablist" aria-label="设置范围">
        {(["category", "general"] as const).map((id) => <button type="button" role="tab" key={id} aria-selected={active === id} className={active === id ? "is-active" : ""}
          onMouseDown={(event) => event.preventDefault()} onClick={() => setTab(id)}>{id === "category" ? CATEGORY_LABEL[category] : "通用"}</button>)}
      </span> : <b>通用</b>}
      <span className="sms-spacer" />
      <button type="button" className="sms-close" aria-label="关闭菜单设置" title="关闭（Esc）" onMouseDown={(event) => event.preventDefault()} onClick={onClose}><NextIcon name="close" size={13} /></button>
    </div>
    <div className="sms-body">
      {active === "category" ? categorySection(category, s, onChange, onLink) : <>
        <Row label="显示的分类" stacked>
          <SuperMenuCategoryPicker compact value={s.visibleCategories} onChange={(value) => onChange("visibleCategories", value)} />
        </Row>
        <Row label="分类栏" stacked hint={s.categoryBarMode === "auto" && !s.visibleCategories.includes(",")
          ? "分类栏已隐藏，可到「设置 → 超级菜单」重新选择分类"
          : "自动模式下，只选一项时隐藏分类栏，五项及以上只显示图标"}>
          <Segmented label="分类栏" value={s.categoryBarMode} onChange={(mode) => onChange("categoryBarMode", mode)}
            options={[["auto", "自动"], ["labels", "图文"], ["icons", "仅图标"]]} />
        </Row>
        <Row label="字体大小"><Stepper label="字体大小" value={s.menuFontSize} min={12} max={30} step={1} onChange={(value) => onChange("menuFontSize", value)} /></Row>
        <Row label="菜单宽度"><Stepper label="菜单宽度" value={s.menuMaxWidth} min={300} max={500} step={10} onChange={(value) => onChange("menuMaxWidth", value)} /></Row>
        <Row label="子菜单每批条目" hint="向下滚动时追加同样条数"><Stepper label="子菜单每批条目" value={s.maxSingleLoadCount} min={5} max={50} step={5} onChange={(value) => onChange("maxSingleLoadCount", value)} /></Row>
        <Row label="快速加载子菜单" hint="一次加载全部条目，条目多时可能卡顿"><Switch label="快速加载子菜单" on={s.quickLoadSubmenu} onChange={(on) => onChange("quickLoadSubmenu", on)} /></Row>
        <Row label="菜单位置" stacked><Segmented label="菜单位置" value={s.showMenuLocation} onChange={(value) => onChange("showMenuLocation", value)}
          options={[["NA", "默认"], ["CenterScreen", "屏幕中央"], ["MouseAround", "鼠标周围"], ["MouseRightBottom", "鼠标右下"]]} /></Row>
      </>}
    </div>
    <div className="sms-foot"><span>修改立即生效</span><span className="sms-spacer" />
      <button type="button" className="sms-all" onMouseDown={(event) => event.preventDefault()} onClick={onOpenAll}>全部设置…</button></div>
  </div>;
}

/** Gear tile beside the category bar; same chrome as the six category tiles. */
export function SuperMenuSettingsGear({ open, onToggle, style, strip = false }: { open: boolean; onToggle: () => void; style?: React.CSSProperties; strip?: boolean }): JSX.Element {
  return <button type="button" className={`sms-gear${strip ? " sms-gear--strip" : ""}${open ? " is-active" : ""}`} aria-label="超级菜单设置" aria-expanded={open}
    title={strip ? "菜单设置（也可右键分类）" : "菜单设置"} style={style} onMouseDown={(event) => event.preventDefault()} onClick={onToggle}><NextIcon name="gear" size={strip ? 16 : 20} /></button>;
}
