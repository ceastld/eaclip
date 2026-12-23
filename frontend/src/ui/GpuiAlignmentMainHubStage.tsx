import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { settingsSections, matchesSettingsLayout, settingsFieldLabel } from "./settingsLayout";
import { SettingsQuickPasteShortcutsNote } from "./SettingsQuickPasteShortcutsNote";
import tokens from "../../../ui-design/clip-main.tokens.json";
import { CLIP_LIST_FONT_SIZE } from "./GpuiListSettingsPopover";
import { NextIcon, type NextIconName } from "./GpuiAlignmentNextStage";
import { GpuiAlignmentLanStage } from "./GpuiAlignmentLanStage";
import { GpuiAlignmentTextActionsStage } from "./GpuiAlignmentTextActionsStage";
import { GpuiSuperMenuSettingsPreview, type SuperMenuAnchorRequest, type SuperMenuPreviewValues } from "./GpuiSuperMenuSettingsPreview";
import { GpuiDeviceSyncSettingsPreview } from "./GpuiDeviceSyncSettingsPreview";
import { createDeviceSyncSettingsPreviewState } from "./deviceSyncSettingsPreviewModel";
import { GpuiUpdateSettingsPreview } from "./GpuiUpdateSettingsPreview";
import "./GpuiAlignmentSettingsStage.css";
import "./GpuiAlignmentMainHubStage.css";
import { GpuiAlignmentReopenStage } from "./GpuiAlignmentReopenStage";
import { openCloudFavoritesEditor } from "./gpuiFavoritePreview";

type Language = "zh" | "en";
type Copy = readonly [string, string];
type Kind = "home" | "feature" | "settings" | "support";
type Page = { id: string; label: Copy; icon: NextIconName; kind: Kind; keywords?: string };
type Field = { id: string; page: string; label: Copy; kind: "toggle" | "number" | "choice" | "text"; value: boolean | number | string; options?: Copy[]; min?: number; max?: number };

// Proposal only: settings contain device pairing and secondary tool management.
// Transfer conversations stay beside the clipboard window.
const GROUPS: { label: Copy | null; pages: Page[] }[] = [
  { label: null, pages: [
    { id: "home", label: ["首页", "Home"], icon: "layout-sidebar", kind: "home", keywords: "概览 状态 快捷 日志 重启 退出 托盘 账号 登录 邮箱注册 云端收藏 云端编辑器 容量 本地命令接口 Alinko account login register sign up cloud favorites cloud editor capacity local command interface CLI overview status" }
  ] },
  { label: ["基本设置", "Basics"], pages: [
    { id: "clip", label: ["剪贴板", "Clipboard"], icon: "clipboard", kind: "settings" },
    { id: "trigger", label: ["快捷键与唤起", "Shortcuts"], icon: "keyboard", kind: "settings", keywords: "触发 Triggers" },
    { id: "global", label: ["启动与外观", "Startup & theme"], icon: "sliders", kind: "settings", keywords: "全局 系统 Global" }
  ] },
  { label: ["功能与工具", "Features"], pages: [
    { id: "quickPaste", label: ["便捷粘贴", "Quick paste"], icon: "paste", kind: "settings" },
    { id: "panel", label: ["收藏面板", "Favorites panel"], icon: "star", kind: "settings" },
    { id: "menu", label: ["超级菜单", "Super menu"], icon: "list", kind: "settings", keywords: "文件菜单 书签 窗口 文本菜单 text menu" },
    { id: "explorer", label: ["资源管理器", "Explorer"], icon: "all", kind: "feature", keywords: "重开 历史 目录 排除 reopen history folders" },
    { id: "devices", label: ["跨设备", "Devices"], icon: "laptop", kind: "settings", keywords: "局域网互传 设备发现与互传 设备互传 连接 附近设备 配对码 同账号设备 跨网发现 直连 同步 手机 Alinko VPN lan transfer pairing connections sync discovery" },
  ] },
  { label: ["数据与支持", "Data & help"], pages: [
    { id: "data", label: ["数据管理", "Data"], icon: "folder-open", kind: "support", keywords: "数据位置 日志 配置 旧版 清空 备份" },
    { id: "help", label: ["帮助", "Help"], icon: "file", kind: "support", keywords: "文档 命令 快捷键 docs" },
    { id: "about", label: ["关于与更新", "Updates"], icon: "refresh", kind: "support", keywords: "版本 更新 下载 version" }
  ] }
];
const TEXT_ACTIONS_PAGE: Page = { id: "textActions", label: ["文本操作", "Text actions"], icon: "text", kind: "feature", keywords: "超级菜单 文本菜单 规则 正则 翻译 rules text menu" };
const PAGES = [...GROUPS.flatMap((group) => group.pages), TEXT_ACTIONS_PAGE];

const choice = (page: string, id: string, label: Copy, options: Copy[], value = 0): Field =>
  ({ id, page, label, kind: "choice", options, value: String(value) });
const toggle = (page: string, id: string, label: Copy, value = false): Field =>
  ({ id, page, label, kind: "toggle", value });
const number = (page: string, id: string, label: Copy, value: number, min = 0, max?: number): Field =>
  ({ id, page, label, kind: "number", value, min, max });
const textField = (page: string, id: string, label: Copy, value = ""): Field =>
  ({ id, page, label, kind: "text", value });
const positions: Copy[] = [["自动", "Auto"], ["屏幕中心", "Center"], ["鼠标周围", "Near cursor"], ["鼠标右下", "Below cursor"]];
const actions: Copy[] = [["打开", "Open"], ["复制", "Copy"], ["粘贴", "Paste"]];
const FIELDS: Field[] = [
  toggle("global", "LaunchAtStartup", ["开机自启", "Start at login"], true),
  toggle("global", "RunAsAdministrator", ["以管理员身份运行", "Run as admin"]),
  choice("global", "UiThemeMode", ["界面主题", "Theme"], [["跟随系统", "System"], ["浅色", "Light"], ["深色", "Dark"], ["自定义", "Custom"]]),
  choice("global", "UiLanguage", ["界面语言", "Language"], [["跟随系统", "System"], ["中文", "中文"], ["English", "English"]]),
  textField("global", "WindowBackgroundColor", ["背景色", "Background"], "#FFFFFF"),
  textField("global", "FontForegroundColor", ["前景色", "Foreground"], "#000000"),
  textField("global", "WindowBackgroundImagePath", ["窗口背景图", "Background image"]),
  number("global", "WindowBackgroundBlend", ["背景混合比例", "Blend"], 70, 0, 100),
  toggle("global", "WindowBackgroundFrostedGlass", ["背景毛玻璃", "Blur"], true),
  { id: "tray", page: "home", label: ["显示托盘图标", "Tray icon"], kind: "toggle", value: true },
  { id: "closeMain", page: "home", label: ["关闭主界面时", "When closing main window"], kind: "choice", value: "tray", options: [["缩小到托盘", "Minimize to tray"], ["退出程序", "Exit"]] },
  textField("trigger", "HotkeyClipToggle", ["显示/隐藏剪贴板窗口", "Toggle clipboard"], "Ctrl + `"),
  textField("trigger", "HotkeyFavorToggle", ["收藏面板", "Favorites panel"], "Ctrl + Shift + `"),
  textField("trigger", "HotkeySuperMenu", ["打开超级菜单", "Open Super menu"], "Win + `"),
  toggle("trigger", "UseWinVShortcut", ["使用 Win+V 打开剪贴板", "Use Win+V"]),
  choice("trigger", "ShowWindowLocation", ["打开剪贴板窗口时的位置", "Window position"], positions, 3),
  toggle("trigger", "EnableVvTabTextInstruction", ["文本指令 vv+Tab / vvv", "Type vv+Tab / vvv"]),
  textField("quickPaste", "HotkeyQuickPaste", ["便捷粘贴", "Quick paste"], "Alt + `"),
  choice("quickPaste", "MouseWheelTrigger", ["鼠标侧键 + 滚轮", "Side button + wheel"], [["关闭", "Off"], ["侧键 X1", "X1"], ["侧键 X2", "X2"]]),
  number("quickPaste", "ListLimit", ["非置顶条数", "Unpinned items"], 25, 3, 50),
  toggle("quickPaste", "RememberSelection", ["记忆选中项", "Remember selection"], true),
  number("quickPaste", "SelectionMemorySeconds", ["记忆有效期（秒）", "Remember for (s)"], 10, 0, 300),
  number("quickPaste", "BurstGapSeconds", ["爆发间隔（秒）", "Burst gap (s)"], 45, 0, 300),
  number("quickPaste", "MaxQueueLength", ["队列上限", "Queue limit"], 12, 1, 50),
  number("quickPaste", "SessionIdleSeconds", ["空闲超时（秒）", "Idle timeout (s)"], 60, 10, 600),
  choice("clip", "ClipListExecuteMode", ["粘贴方式", "Paste on"], [["单击", "Click"], ["复制+双击", "Copy + 2×"], ["双击", "2× click"]]),
  choice("clip", "DismissBehavior", ["隐藏方式", "Hide mode"], [["常规", "Normal"], ["贴边", "Edge"], ["折叠", "Fold"]]),
  number("clip", "MaxItemSize", ["记录历史条目上限", "History limit"], 100, 1),
  toggle("clip", "PlainTextPasteByDefault", ["富文本默认处理方式", "Rich text mode"]),
  toggle("clip", "UsingNumberKeyToPaste", ["使用数字键进行粘贴", "Number-key paste"], true),
  toggle("clip", "PasteWithNewLine", ["粘贴文本时自动换行", "Append newline"]),
  toggle("clip", "StandardPaste", ["默认规范粘贴", "Normalize paste"]),
  number("clip", "DefaultPasteDelay", ["粘贴前延迟", "Paste delay"], 0, 0, 2000),
  textField("clip", "UseShiftInsertToPasteProc", ["使用 Shift+Insert 粘贴的进程", "Apps using Shift+Insert"]),
  toggle("clip", "AllowDuplicateCopy", ["允许重复复制", "Allow duplicate copies"]),
  toggle("clip", "IgnoreWhiteSpace", ["忽略空白剪贴板内容", "Ignore whitespace"]),
  toggle("clip", "ShowCopyMessage", ["剪贴板改变时提示", "Notify on copy"]),
  choice("clip", "CopyToastPlacement", ["提示位置", "Notification position"], [["屏幕右下", "Bottom right"], ["屏幕右上", "Top right"], ["底部居中", "Bottom center"]]),
  number("clip", "ClipListFontSizePx", ["列表字体大小", "List font size"], CLIP_LIST_FONT_SIZE.default, CLIP_LIST_FONT_SIZE.min, CLIP_LIST_FONT_SIZE.max),
  choice("clip", "ClipListLayoutDensity", ["列表布局密度", "Density"], [["紧凑", "Compact"], ["宽松", "Relaxed"]]),
  toggle("clip", "ClipListImageHoverPreviewEnabled", ["图片与视频悬停预览", "Image and video hover previews"]),
  number("clip", "ClipListImagePreviewMaxHeightPx", ["列表图片预览最大高度", "Max image height"], 160, 40, 640),
  toggle("clip", "ClipListSeparatePinnedUi", ["单独分栏显示置顶项", "Pinned tab"]),
  toggle("clip", "ClearFilterWhileHide", ["隐藏窗口后清空筛选", "Clear filters on hide"]),
  textField("clip", "FilterItems", ["分类标签", "Tabs"], "文本 · 图片 · 文件"),
  toggle("clip", "EnableNoFocusMode", ["无焦点模式", "Keep app focus"], true),
  toggle("clip", "AutoScrollToTop", ["自动回到顶部", "Auto-return to top"], true),
  number("clip", "AutoScrollToTopIdleSeconds", ["闲置时间（秒）", "Idle time (s)"], 60, 1, 86400),
  textField("clip", "BlackList", ["黑名单", "Blocked apps"]),
  toggle("clip", "MaskSensitiveText", ["遮挡疑似密码和密钥", "Mask passwords and keys"]),
  toggle("clip", "DoNotRemindOnClear", ["清空时不提示", "Skip clear prompt"]),
  number("clip", "SplitLinesMaxCount", ["按行拆分最大行数", "Split limit"], 500, 10, 5000),
  textField("clip", "TextProcessExpresstion", ["预处理表达式", "Preprocessing expression"]),
  toggle("clip", "CollectQuickerSteps", ["收集Quicker步骤", "Record Quicker steps"], true),
  { id: "syncEnabled", page: "devices", label: ["剪贴板同步", "Clipboard sync"], kind: "toggle", value: true },
  { id: "syncImages", page: "devices", label: ["同步图片", "Sync images"], kind: "toggle", value: true },
  choice("panel", "PanelStyle", ["面板样式", "Panel style"], [["网格", "Grid"], ["列表", "List"], ["紧凑", "Compact"], ["仅图标", "Icons"]], 1),
  choice("panel", "ShowWindowLocation1", ["打开超级面板时的位置", "Position"], positions, 3),
  choice("panel", "FolderDefaultClickAction", ["文件夹单击默认行为", "Folder click"], actions),
  choice("panel", "FileDefaultClickAction", ["文件单击默认行为", "File click"], actions),
  { id: "record", page: "explorer", label: ["记录资源管理器历史", "Record folder history"], kind: "toggle", value: true },
  { id: "reopen", page: "explorer", label: ["重开菜单显示数量", "Folders in Reopen"], kind: "number", value: 10 }
];

const HELP_ARTICLES: { id: string; title: Copy; summary: Copy }[] = [
  { id: "start", title: ["快速上手", "Getting started"], summary: ["打开剪贴板、收藏与超级面板的常用方式。", "Common ways to open clipboard, favorites and panels."] },
  { id: "keys", title: ["快捷键与数字粘贴", "Shortcuts & number paste"], summary: ["列表、编辑与便捷粘贴中的键盘操作。", "Keyboard use in the list, editor and quick paste."] },
  { id: "menu", title: ["超级菜单", "Super menu"], summary: ["文件、窗口、文本与书签菜单的触发和配置。", "Triggers and setup for file, window, text and bookmark menus."] },
  { id: "commands", title: ["命令参考", "Command reference"], summary: ["查看 Clip 支持的本地命令和参数。", "Browse local Clip commands and their parameters."] }
];

const normalizePage = (id: string): string => ["lan", "deviceSync"].includes(id) ? "devices" : id;
const SAMPLE_DATA_FOLDER = "C:\\Users\\Alex\\Documents\\Quicker\\Ceastld";

export function GpuiAlignmentMainHubStage({ language, initialPage = "home", onPage, onOpenClipboard }: {
  language: Language; initialPage?: string; onPage?: (id: string) => void; onOpenClipboard?: () => void;
}): JSX.Element {
  const copy = (value: Copy) => value[language === "en" ? 1 : 0];
  const lang = language === "en" ? 1 : 0;
  const labelFor = (field: Field) => settingsFieldLabel(field.id, copy(field.label), lang);
  const [selected, setSelected] = useState(PAGES.some((page) => page.id === normalizePage(initialPage)) ? normalizePage(initialPage) : "home");
  const [query, setQuery] = useState("");
  const [values, setValues] = useState<Record<string, boolean | number | string>>({});
  const [menuValues, setMenuValues] = useState<SuperMenuPreviewValues>({});
  const [menuAnchor, setMenuAnchor] = useState<SuperMenuAnchorRequest>({ id: "general", generation: 0 });
  const [folders, setFolders] = useState(["D:\\Work\\Projects", "D:\\Work\\References"]);
  const [folderDraft, setFolderDraft] = useState<string | null>(null);
  const [resetFolder, setResetFolder] = useState(false);
  const [clearScope, setClearScope] = useState<"unpinned" | "all" | null>(null);
  const [deviceSync, setDeviceSync] = useState(createDeviceSyncSettingsPreviewState);
  const [accountPreview, setAccountPreview] = useState(false);
  const [favoritesSync, setFavoritesSync] = useState<"off" | "on" | "paused">("off");
  const [confirmMerge, setConfirmMerge] = useState(false);
  const [accountSync, setAccountSync] = useState(false);
  const [disconnected, setDisconnected] = useState<string[]>([]);
  const [article, setArticle] = useState("start");
  const [toast, setToast] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const bodyRef = useRef<HTMLElement>(null);
  useEffect(() => { if (PAGES.some((page) => page.id === normalizePage(initialPage))) setSelected(normalizePage(initialPage)); }, [initialPage]);
  useEffect(() => { bodyRef.current?.scrollTo({ top: 0 }); }, [selected, query]);
  useEffect(() => {
    if (!toast) return;
    const timer = window.setTimeout(() => setToast(null), 1800);
    return () => window.clearTimeout(timer);
  }, [toast]);

  const page = PAGES.find((item) => item.id === selected) ?? PAGES[0];
  const open = (id: string) => {
    setConfirmMerge(false);
    setSelected(id); setQuery(""); onPage?.(id);
    if (id === "menu") setMenuAnchor((current) => ({ id: "general", generation: current.generation + 1 }));
  };
  // External windows stay separate; the preview only reports what would open.
  const launch = (label: string) => label === copy(["剪贴板", "Clipboard"]) && onOpenClipboard
    ? onOpenClipboard() : setToast(copy(["将打开：", "Would open: "]) + label);
  const value = (field: Field) => values[field.id] ?? field.value;
  const setValue = (id: string, next: boolean | number | string) => setValues((current) => ({ ...current, [id]: next }));

  const needle = query.trim().toLocaleLowerCase();
  const pageHits = needle ? PAGES.filter((item) => [copy(item.label), item.keywords ?? "", item.id].join(" ").toLocaleLowerCase().includes(needle)) : [];
  const fieldHits = needle ? FIELDS.filter((field) => [copy(field.label), field.id].join(" ").toLocaleLowerCase().includes(needle)
    || matchesSettingsLayout(field.page, field.id, needle, lang)) : [];
  const articleHits = needle ? HELP_ARTICLES.filter((item) => [copy(item.title), copy(item.summary)].join(" ").toLocaleLowerCase().includes(needle)) : [];
  const pageCount = (id: string) => (pageHits.some((item) => item.id === id) ? 1 : 0)
    + (id === "menu" && pageHits.some((item) => item.id === "textActions") ? 1 : 0)
    + fieldHits.filter((field) => field.page === id).length + (id === "help" ? articleHits.length : 0);

  const style = Object.fromEntries(Object.entries(tokens.settingsNavigationProposal).map(([key, raw]) => {
    const unit = key.endsWith("Ms") ? "ms" : key.endsWith("Chars") ? "em" : key.endsWith("Percent") ? "%"
      : key.endsWith("Opacity") || key.endsWith("LineHeight") ? "" : "px";
    return [`--settings-preview-${key}`, `${raw}${unit}`];
  })) as CSSProperties;

  const fieldRow = (field: Field) => <div className="settings-preview-row" key={field.id}>
    <div className="settings-preview-field-title"><label htmlFor={`hub-${field.id}`}>{labelFor(field)}</label></div>
    {field.kind === "toggle" ? <button id={`hub-${field.id}`} type="button" role="switch" aria-checked={Boolean(value(field))}
      className={`settings-preview-switch${value(field) ? " is-on" : ""}`} onClick={() => setValue(field.id, !value(field))}><span /></button>
      : field.kind === "text" ? <input type="text" id={`hub-${field.id}`} className="hub-setting-text" value={String(value(field))}
        onChange={(event) => setValue(field.id, event.target.value)} />
      : field.kind === "number" ? <input id={`hub-${field.id}`} className="settings-preview-number" type="number" min={field.min ?? 1} max={field.max}
        onBlur={(event) => {
          if (field.min == null || field.max == null) return;
          const n = event.target.valueAsNumber;
          setValue(field.id, Number.isFinite(n) ? Math.min(field.max, Math.max(field.min, Math.round(n))) : field.value);
        }}
        value={Number(value(field))} onChange={(event) => setValue(field.id, Number(event.target.value))} />
      : <div className="main-hub-segment" role="radiogroup" aria-label={copy(field.label)}>{field.options!.map((option, index) => {
        const id = field.id === "closeMain" ? (index ? "exit" : "tray") : String(index);
        return <button key={id} type="button" role="radio" aria-checked={value(field) === id} onClick={() => setValue(field.id, id)}>{copy(option)}</button>;
      })}</div>}
  </div>;
  const card = (title: Copy, rows: ReactNode, extra?: ReactNode) => <section className="settings-preview-group">
    <h2>{copy(title)}</h2>{extra}<div className="settings-preview-card">{rows}</div>
  </section>;
  const fieldsCard = (id: string) => {
    const fields = FIELDS.filter((field) => field.page === id);
    const groups = (id === "global" ? ["homeGlobal", "global"] : [id])
      .flatMap((pageId) => settingsSections(pageId, fields, (field) => field.id, lang).groups);
    const extra = groups.filter((group) => group.hint);
    return <>
      {groups.filter((group) => !group.hint).map(({ title, items }) => <section key={title} className="settings-preview-group">
        <h2>{title}</h2><div className="settings-preview-card">{items.map(fieldRow)}</div>
      </section>)}
      {extra.length > 0 && <div className="settings-preview-card hub-details">
        {extra.map(({ title, hint, items }) => <details key={items[0].id} onToggle={(event) => {
          if (event.currentTarget.open) event.currentTarget.scrollIntoView({ block: "nearest" });
        }}>
          <summary>{title}<small>{hint}</small></summary>{items.map(fieldRow)}
        </details>)}
        {id === "quickPaste" && <details><summary>{copy(["快捷操作", "Quick actions"])}</summary><SettingsQuickPasteShortcutsNote /></details>}
      </div>}
      {id === "trigger" && <button className="hub-related" onClick={() => open("quickPaste")}>{copy(["便捷粘贴快捷键与鼠标侧键", "Quick paste shortcut & mouse buttons"])}</button>}
      {id === "global" && <button className="hub-related" onClick={() => open("home")}>{copy(["首页 · 托盘图标与关闭行为", "Home · Tray icon & closing behavior"])}</button>}
      {id === "panel" && <button className="hub-related" onClick={() => open("trigger")}>{copy(["修改收藏面板快捷键", "Change the Favorites panel shortcut"])}</button>}
    </>;
  };

  const cloudHelp = copy([
    "同步收藏、目录、图片和富文本内嵌资源，普通文件仅同步路径。本机收藏只绑定一个账号，暂停或退出登录后仍保留。\n最多 10000 项 · 附件上限 256 MiB · 单个上限 64 MiB",
    "Sync favorites, folders, images and embedded resources. Other files sync as paths. The local library stays linked to one account and is kept when you pause or sign out.\nUp to 10000 items · 256 MiB of attachments · 64 MiB per file"
  ]);
  const cloudStatus = !accountPreview ? copy(["登录后可同步和在线编辑收藏", "Sign in to sync and edit favorites online"])
    : favoritesSync === "off" ? copy(["未开启同步", "Sync off"])
    : (favoritesSync === "paused" ? copy(["已暂停 · ", "Paused · "]) : "")
      + copy(["上次同步 12-13 03:01:27 · 39 项", "Last synced 12-13 03:01:27 · 39 items"]);
  const home = () => <div className="main-hub-home">
    <section className="main-hub-overview">
      <div className="main-hub-hero">
        <div><strong>ClipHost</strong><small>0.31.31</small><span className="main-hub-pill"><i />{copy(["剪贴板监听中", "Capturing"])}</span></div>
        <div className="main-hub-actions">
          {accountPreview && <span title={copy(["在「跨设备」中管理剪贴板同步", "Manage clipboard sync under Devices"])}>
            {copy(["示例用户", "Example user"])}
          </span>}
          <button type="button" className={accountPreview ? "" : "primary"}
            title={accountPreview ? undefined : copy(["可在浏览器中登录或用邮箱注册。登录后自动查找同账号设备，云端收藏和剪贴板同步可分别开启。", "Sign in or register by email in your browser to discover your devices. Favorites and clipboard sync are optional and independent."])}
            onClick={() => { setConfirmMerge(false); setAccountPreview(!accountPreview); }}>
            {accountPreview ? copy(["退出登录", "Sign out"]) : copy(["登录", "Sign in"])}
          </button>
        </div>
      </div>
      <div className="settings-preview-card">
        <div className="settings-preview-row main-hub-cloud">
          <div className="main-hub-cloud-info">
            <NextIcon name="cloud" size={20} />
            <div>
              <div className="settings-preview-field-title"><strong>{copy(["云端收藏", "Cloud favorites"])}</strong>
                <span className="settings-preview-help" title={cloudHelp} aria-label={cloudHelp}>?</span>
              </div>
              <small>{cloudStatus}</small>
            </div>
          </div>
          {accountPreview && <div className="main-hub-actions">
            {favoritesSync === "on" ? <>
              <button type="button" onClick={() => setToast(copy(["已同步（样例）", "Synced (sample)"]))}>{copy(["立即同步", "Sync now"])}</button>
              <button type="button" onClick={() => setFavoritesSync("paused")}>{copy(["暂停同步", "Pause"])}</button>
            </> : !confirmMerge && <button type="button" onClick={() => setConfirmMerge(true)}>
              {favoritesSync === "paused" ? copy(["恢复同步", "Resume sync"]) : copy(["开启同步", "Enable sync"])}
            </button>}
            <button type="button" className={confirmMerge ? "" : "primary"} onClick={openCloudFavoritesEditor}
              title={favoritesSync === "on"
                ? copy(["在浏览器中使用 Alinko 账号。保存的修改会同步到已开启同步的电脑。", "Use your Alinko account in the browser. Saved changes sync to computers with sync enabled."])
                : copy(["在浏览器中使用 Alinko 账号。首次上传本机收藏，请先开启同步。", "Use your Alinko account in the browser. Enable sync to upload local favorites for the first time."])}>
              {copy(["打开云端编辑器", "Open cloud editor"])}
            </button>
          </div>}
        </div>
        {accountPreview && confirmMerge && <div className="settings-preview-row main-hub-cloud-confirm">
          <small>{copy(["首次合并保留两端独有的收藏。同一收藏夹沿用云端名称和归属，合并成员。不同正文保留副本。之后自动双向同步，云端由服务端加密保存。",
            "First sync keeps items unique to either device. Matching folders use the cloud name and parent and combine their members. Conflicting content is kept as a copy. Two-way sync follows, with server-side encryption."])}</small>
          <div className="main-hub-actions">
            <button type="button" onClick={() => setConfirmMerge(false)}>{copy(["取消", "Cancel"])}</button>
            <button type="button" className="primary" onClick={() => { setFavoritesSync("on"); setConfirmMerge(false); }}>{copy(["确认合并并同步", "Merge and sync"])}</button>
          </div>
        </div>}
      </div>
    </section>
    <section className="main-hub-status" aria-label={copy(["状态", "Status"])}>
      {([
        ["clipboard", ["剪贴板设置", "Clipboard settings"], ["调整粘贴方式、历史上限和列表显示", "Adjust pasting, history and list display"], () => open("clip")],
        ["laptop", ["跨设备", "Devices"], ["连接设备与同步剪贴板", "Connect devices and sync clipboard"], () => open("devices")],
        ["refresh", ["软件更新", "Updates"], ["检查与安装新版本", "Check and install updates"], () => open("about")]
      ] as const).map(([icon, title, detail, run]) => <button key={icon} type="button" className="main-hub-tile" title={copy(detail)} onClick={run}>
        <NextIcon name={icon} size={18} /><b>{copy(title)}</b><NextIcon name="chevron-right" size={12} />
      </button>)}
    </section>
    {card(["快捷打开", "Quick open"], <div className="main-hub-launch">
      {([["clipboard", ["剪贴板", "Clipboard"]], ["star", ["超级面板", "Panel"]], ["list", ["超级菜单", "Super menu"]], ["file", ["文件菜单", "Files"]],
        ["desktop", ["窗口菜单", "Windows"]], ["link", ["书签", "Bookmarks"]], ["star", ["收藏", "Favorites"]],
        ["paste", ["剪贴板菜单", "Clipboard menu"]]] as const)
        .map(([icon, label]) => <button key={copy(label)} type="button" onClick={() => launch(copy(label))}><NextIcon name={icon} size={18} /><span>{copy(label)}</span></button>)}
    </div>)}
    {card(["托盘与关闭", "Tray & close"], FIELDS.filter((field) => field.page === "home").map(fieldRow))}
    {card(["程序管理", "App"], <>
      <div className="settings-preview-row"><span>{copy(["本地命令接口", "Local command interface"])}</span><span className="main-hub-muted">{copy(["已就绪", "Ready"])}</span></div>
      <div className="settings-preview-row"><span>{copy(["遇到问题时查看日志", "View logs to investigate a problem"])}</span><span className="main-hub-actions">
        <button type="button" onClick={() => open("data")}>{copy(["查看日志", "View log"])}</button>
        <button type="button" onClick={() => setToast(copy(["已复制日志（样例）", "Log copied (sample)"]))}>{copy(["复制日志", "Copy log"])}</button>
      </span></div>
      <div className="settings-preview-row"><span>{copy(["重启或退出剪贴板", "Restart or quit ClipHost"])}</span><span className="main-hub-actions">
        <button type="button" onClick={() => setToast(copy(["设计预览不会重启", "Preview does not restart"]))}>{copy(["重启", "Restart"])}</button>
        <button type="button" className="is-danger" onClick={() => setToast(copy(["设计预览不会退出", "Preview does not exit"]))}>{copy(["退出", "Exit"])}</button>
      </span></div>
    </>)}
  </div>;

  const data = () => {
    const heading = (icon: NextIconName, label: Copy) => <span className="hub-data-title"><NextIcon name={icon} size={16} />{copy(label)}</span>;
    const folderLink = (label: Copy) => <button type="button" className="hub-data-link" onClick={() => launch(copy(label))}>{copy(["打开目录", "Open folder"])}</button>;
    const cancel = () => resetFolder ? setResetFolder(false) : setFolderDraft(null);
    const preview = (action: "folder" | "clear") => {
      if (action === "folder") {
        setResetFolder(false);
        setFolderDraft(null);
      } else {
        setClearScope(null);
      }
      setToast(copy(["设计预览不会修改数据", "Preview does not change data"]));
    };
    return <div className="hub-data">
      {card(["数据位置", "Data location"], <>
        <div className="settings-preview-row hub-data-current">
          <div>
            <div className="hub-data-heading">{heading("folder-open", ["历史、收藏和图片", "History, favorites and images"])}
              <span className="hub-data-status">{copy(["使用旧版目录", "Using legacy folder"])}</span>
            </div>
            <div className="hub-data-path" title={SAMPLE_DATA_FOLDER}>
              {!resetFolder && folderDraft?.trim() === SAMPLE_DATA_FOLDER ? copy(["留空使用默认目录", "Leave blank to use the default folder"])
                : <>{folderDraft !== null && !resetFolder && copy(["当前目录 ", "Current folder "])}{SAMPLE_DATA_FOLDER}</>}
            </div>
          </div>
          <div className="main-hub-actions">
            {folderDraft === null && <button type="button" onClick={() => setFolderDraft(SAMPLE_DATA_FOLDER)}>{copy(["更改…", "Change…"])}</button>}
            {folderLink(["数据目录", "Data folder"])}
          </div>
        </div>
        {folderDraft !== null && <div className="settings-preview-row hub-data-editor">
          {resetFolder ? <small>{copy(["恢复默认目录并重启？已有数据会保留在原目录。", "Restore the default folder and restart? Existing data stays in place."])}</small>
            : <div className="main-hub-actions">
              <input aria-label={copy(["数据位置", "Data folder"])} autoFocus value={folderDraft} onChange={(event) => setFolderDraft(event.target.value)}
                onKeyDown={(event) => { if (event.key === "Escape" && !event.nativeEvent.isComposing) cancel(); }}
                placeholder={copy(["留空使用内置默认", "Leave blank for the built-in location"])} />
              <button type="button" onClick={() => setFolderDraft("D:\\ClipHost")}>{copy(["浏览…", "Browse…"])}</button>
            </div>}
          <div className="main-hub-actions">
            {!resetFolder && <button type="button" className="hub-data-link" onClick={() => setResetFolder(true)}>{copy(["恢复默认", "Restore default"])}</button>}
            <button type="button" onClick={cancel}>{copy(["取消", "Cancel"])}</button>
            <button type="button" className="hub-data-save" onClick={() => preview("folder")}>{resetFolder ? copy(["恢复默认", "Restore default"]) : copy(["保存", "Save"])}</button>
          </div>
        </div>}
        <div className="settings-preview-row">{heading("gear", ["配置文件", "Configuration"])}
          <div className="main-hub-actions">{folderLink(["配置目录", "Config folder"])}</div></div>
      </>)}
      {card(["维护", "Maintenance"], <>
        <div className="settings-preview-row">{heading("file", ["运行日志", "Logs"])}
          <div className="main-hub-actions">
            <button type="button" className="hub-data-link" onClick={() => launch(copy(["最新日志", "Latest log"]))}>{copy(["查看最新", "View latest"])}</button>
            <button type="button" className="hub-data-link" onClick={() => setToast(copy(["已复制日志（样例）", "Log copied (sample)"]))}>{copy(["复制日志", "Copy log"])}</button>
            {folderLink(["日志目录", "Log folder"])}
          </div>
        </div>
        <div className="settings-preview-row">{heading("refresh", ["ClipHost", "ClipHost"])}
          <div className="main-hub-actions"><button type="button" onClick={() => setToast(copy(["设计预览不会重启", "Preview does not restart"]))}>{copy(["重启程序", "Restart"])}</button></div>
        </div>
      </>)}
      {card(["清空历史", "Clear history"], <>
        <div className={clearScope ? "settings-preview-row hub-data-editor" : "settings-preview-row"}>
          {heading("clipboard", ["剪贴板历史", "Clipboard history"])}
          {clearScope && <small className="hub-data-warning">{clearScope === "unpinned"
            ? copy(["清空所有非置顶记录？可在 5 秒内撤销，之后将永久删除。", "Clear all unpinned records? You have 5 seconds to undo before permanent deletion."])
            : copy(["清空全部记录（含置顶）？可在 5 秒内撤销，之后将永久删除。", "Clear all records, including pinned items? You have 5 seconds to undo before permanent deletion."])}</small>}
          <div className="main-hub-actions">
            <button type="button" onClick={() => setClearScope(clearScope ? null : "unpinned")}>{clearScope ? copy(["取消", "Cancel"]) : copy(["清空非置顶", "Clear unpinned"])}</button>
            <button type="button" className="is-danger" onClick={() => clearScope ? preview("clear") : setClearScope("all")}>{clearScope ? copy(["确认清空", "Confirm clear"]) : copy(["清空全部", "Clear all"])}</button>
          </div>
        </div>
      </>)}
    </div>;
  };

  const help = () => {
    const current = HELP_ARTICLES.find((item) => item.id === article) ?? HELP_ARTICLES[0];
    return <div className="main-hub-help">
      <nav aria-label={copy(["帮助文章", "Help articles"])}>{HELP_ARTICLES.map((item) => <button key={item.id} type="button"
        className={item.id === current.id ? "is-active" : ""} onClick={() => setArticle(item.id)}>{copy(item.title)}</button>)}</nav>
      <article><h2>{copy(current.title)}</h2><p>{copy(current.summary)}</p>
        <p className="main-hub-muted">{copy(["正文沿用现有离线帮助内容；此处只展示放入主界面后的位置与导航。", "Body reuses the existing offline help; this shows only its place in the main window."])}</p></article>
    </div>;
  };

  const results = () => <div className="main-hub-results">
    {!pageHits.length && !fieldHits.length && !articleHits.length && <p className="settings-preview-empty">{copy(["没有匹配的功能或设置", "No matching tools or settings"])}</p>}
    {pageHits.length > 0 && <section><h3>{copy(["页面", "Pages"])}</h3>{pageHits.map((item) => <button key={item.id} type="button" onClick={() => open(item.id)}>
      <NextIcon name={item.icon} /><span>{copy(item.label)}</span><small>{copy(item.id === "textActions" ? ["超级菜单", "Super menu"] : GROUPS.find((group) => group.pages.includes(item))?.label ?? ["首页", "Home"])}</small></button>)}</section>}
    {PAGES.map((item) => {
      const hits = fieldHits.filter((field) => field.page === item.id);
      return hits.length ? <section key={item.id}><h3>{copy(item.label)}</h3>
        <div className="settings-preview-card">{hits.map(fieldRow)}</div></section> : null;
    })}
    {articleHits.length > 0 && <section><h3>{copy(["帮助", "Help"])}</h3>{articleHits.map((item) => <button key={item.id} type="button" onClick={() => { open("help"); setArticle(item.id); }}>
      <NextIcon name="file" /><span>{copy(item.title)}</span><small>{copy(item.summary)}</small></button>)}</section>}
  </div>;

  const body = (): ReactNode => {
    if (needle) return results();
    switch (page.id) {
      case "home": return home();
      case "devices": return <GpuiAlignmentLanStage scenario="ready" settingsOnly accountOnline={accountPreview} settingsContent={running => <>
        <GpuiDeviceSyncSettingsPreview language={language} value={deviceSync} onChange={setDeviceSync} showDevices={false} />
        {accountPreview && <section className="lan-connection-section">
          <div className="lan-section-heading"><h3>{copy(["同账号设备", "Account devices"])}{running && <small>2</small>}</h3></div>
          <div className="lan-card">
            <div className="lan-row">
              <span className="lan-row-text"><b>{copy(["同步到同账号设备", "Sync with account devices"])}</b>
                <small>{!running ? copy(["开启互传后自动查找设备", "Turn on sharing to find devices"]) : !accountSync ? copy(["仅连接设备，不自动传输剪贴板", "Connect without syncing the clipboard"]) : deviceSync.enabled
                  ? copy(["两端开启后同步上方所选内容", "Enable on both devices to sync selected content"])
                  : copy(["剪贴板同步总开关已关闭", "Clipboard sync is paused"])}</small></span>
              <button type="button" className={`lan-switch${accountSync ? " is-on" : ""}`} role="switch" aria-checked={accountSync}
                aria-label={copy(["同步到同账号设备", "Sync with account devices"])} onClick={() => setAccountSync(!accountSync)}><span /></button>
            </div>
            {running && [copy(["书房电脑", "Study PC"]), copy(["出差笔记本", "Travel laptop"])].map((name, index) => {
              const blocked = disconnected.includes(name);
              return <div className="lan-row lan-paired-row" key={name}>
                <span className="lan-tile"><NextIcon name={index ? "laptop" : "desktop"} size={18} /><i className={!index && !blocked ? "is-online" : ""} /></span>
                <span className="lan-row-text"><b>{name}</b><small>{blocked ? copy(["已停止自动连接", "Auto-connect off"]) : index ?
                  copy(["账号在线 · 暂未直连", "Online · No direct route"]) : copy(["已直连", "Connected directly"])}</small></span>
                <button type="button" className="lan-text-button" onClick={() => setDisconnected(blocked ? disconnected.filter(x => x !== name) : [...disconnected, name])}>
                  {blocked ? copy(["恢复连接", "Reconnect"]) : index ? copy(["忽略", "Ignore"]) : copy(["断开", "Disconnect"])}</button>
              </div>;
            })}
          </div>
          <p className="lan-section-note">{running ? copy(["支持跨网发现。传输需直连，如局域网或 VPN。", "Transfers need a direct route such as LAN or VPN."]) : copy(["在另一台电脑登录同一 Alinko 账号，无需输入配对码。", "Sign in to the same Alinko account on another PC. No code needed."])}</p>
        </section>}
      </>} />;
      case "textActions": return <div className="main-hub-subpage">
        <nav className="main-hub-breadcrumb" aria-label={copy(["设置位置", "Settings location"])}>
          <button type="button" onClick={() => { open("menu"); setMenuAnchor((current) => ({ id: "text-actions", generation: current.generation + 1 })); }}>{copy(["超级菜单", "Super menu"])}</button>
          <NextIcon name="chevron-right" size={12} /><span>{copy(TEXT_ACTIONS_PAGE.label)}</span>
        </nav>
        <GpuiAlignmentTextActionsStage initialMode="manage" />
      </div>;
      case "explorer": return <GpuiAlignmentReopenStage language={language} initialMode="manage" embedded onFileMenuSettings={() => {
        open("menu"); setMenuAnchor((current) => ({ id: "files", generation: current.generation + 1 }));
      }} />;
      case "menu": return <GpuiSuperMenuSettingsPreview language={language} query="" anchorRequest={menuAnchor} values={menuValues}
        folders={folders} onFolders={setFolders} onValue={(id, next) => setMenuValues((current) => ({ ...current, [id]: next }))} onTrigger={() => open("trigger")} onManageTextActions={() => open("textActions")} />;
      case "data": return data();
      case "help": return help();
      case "about": return <GpuiUpdateSettingsPreview language={language} />;
      default: return fieldsCard(page.id);
    }
  };
  const embedded = !needle && page.kind === "feature";
  const footer = !needle && !["home", "devices", "textActions", "explorer", "help"].includes(page.id);

  return <section className={`gpui-align-stage settings-preview main-hub${embedded ? " is-embedded" : ""}${footer ? "" : " no-footer"}`} style={style}
    lang={language === "en" ? "en" : "zh-CN"} data-gpui-alignment-stage aria-label={copy(["统一主界面设计预览", "Unified main window preview"])}>
    <header className="settings-preview-caption">
      <div className="settings-preview-title main-hub-brand"><NextIcon name="clipboard" size={15} />ClipHost</div>
      <div className="settings-preview-toolbar">
        <div className="settings-preview-search" onClick={() => inputRef.current?.focus()}>
          <NextIcon name="search" size={14} />
          <input ref={inputRef} type="text" value={query} aria-label={copy(["搜索功能和设置", "Search tools and settings"])}
            placeholder={copy(["搜索功能和设置…", "Search settings…"])} onChange={(event) => setQuery(event.target.value)} />
          <button type="button" className={!query ? "is-hidden" : ""} tabIndex={query ? 0 : -1} aria-label={copy(["清除搜索", "Clear search"])}
            onClick={(event) => { event.stopPropagation(); setQuery(""); inputRef.current?.focus(); }}><NextIcon name="close" size={12} /></button>
        </div>
        <span className="settings-preview-drag" />
        <button type="button" className="settings-preview-close" aria-label={copy(["关闭", "Close"])}><NextIcon name="close" /></button>
      </div>
    </header>
    <aside className="settings-preview-sidebar">
      <nav aria-label={copy(["主界面导航", "Main navigation"])}>
        {GROUPS.map((group, index) => <div key={index} className="main-hub-nav-group">
          {group.label && <div className="main-hub-nav-heading">{copy(group.label)}</div>}
          {group.pages.map((item) => {
            const label = copy(item.label);
            const active = !needle && selected === item.id;
            return <div key={item.id} className="main-hub-nav-entry"><button type="button" className={`settings-preview-nav-item${active ? " is-active" : ""}${item.id === "menu" && selected === "textActions" ? " has-active-child" : ""}`}
              aria-current={active ? "page" : undefined} aria-expanded={item.id === "menu" ? selected === "menu" || selected === "textActions" : undefined} title={label} onClick={() => open(item.id)}>
              <NextIcon name={item.icon} />
              <span className="settings-preview-nav-label" data-label={label}><span>{label}</span></span>
              {needle ? <span className="settings-preview-count is-visible">{pageCount(item.id) || ""}</span>
                : <span className="settings-preview-count" />}
            </button>
              {item.id === "menu" && !needle && ["menu", "textActions"].includes(selected) && <button type="button"
                className={`settings-preview-nav-item main-hub-nav-child${selected === "textActions" ? " is-active" : ""}`}
                aria-current={selected === "textActions" ? "page" : undefined} onClick={() => open("textActions")}>
                <NextIcon name="text" size={14} /><span className="settings-preview-nav-label">{copy(TEXT_ACTIONS_PAGE.label)}</span>
              </button>}
            </div>;
          })}
        </div>)}
      </nav>
    </aside>
    <main ref={bodyRef} className={embedded ? "main-hub-embed" : "settings-preview-body"}>{body()}</main>
    {footer ? <footer className="settings-preview-footer">
      <span className="settings-preview-saved"><i className="main-hub-dot" />{page.id === "data" && !needle
        ? copy(["更改数据位置需重启，已有数据不会自动迁移。", "Changing folders requires a restart. Existing data stays in place."])
        : copy(["修改后自动保存", "Auto-saved"])}</span>
      {(page.id !== "data" || needle) && <><span /><button type="button" disabled>{copy(["撤销修改", "Undo"])}</button></>}
    </footer> : null}
    {toast && <div className="main-hub-toast" role="status">{toast}</div>}
  </section>;
}
