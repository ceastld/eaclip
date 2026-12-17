import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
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
type Field = { id: string; page: string; label: Copy; kind: "toggle" | "number" | "choice"; value: boolean | number | string; options?: Copy[]; min?: number; max?: number };

// Proposal only: settings contain device pairing and secondary tool management.
// Transfer conversations stay beside the clipboard window.
const GROUPS: { label: Copy | null; pages: Page[] }[] = [
  { label: null, pages: [
    { id: "home", label: ["首页", "Home"], icon: "layout-sidebar", kind: "home", keywords: "概览 状态 快捷 日志 重启 退出 托盘 账号 登录 邮箱注册 云端收藏 云端编辑器 容量 Alinko account login register sign up cloud favorites cloud editor capacity Quicker overview status" }
  ] },
  { label: ["设置", "Settings"], pages: [
    { id: "global", label: ["全局", "Global"], icon: "sliders", kind: "settings" },
    { id: "trigger", label: ["触发", "Triggers"], icon: "filter", kind: "settings" },
    { id: "quickPaste", label: ["便捷粘贴", "Quick paste"], icon: "paste", kind: "settings" },
    { id: "clip", label: ["剪贴板", "Clipboard"], icon: "clipboard", kind: "settings" },
    { id: "devices", label: ["跨设备", "Devices"], icon: "laptop", kind: "settings", keywords: "局域网 互传 连接 附近设备 配对码 同步 手机 lan transfer pairing connections sync" },
    { id: "panel", label: ["面板", "Panel"], icon: "star", kind: "settings" },
    { id: "explorer", label: ["资源管理器", "Explorer"], icon: "all", kind: "feature", keywords: "重开 历史 目录 排除 reopen history folders" },
    { id: "menu", label: ["超级菜单", "Super menu"], icon: "list", kind: "settings", keywords: "文件菜单 书签 窗口 文本菜单 text menu" }
  ] },
  { label: ["数据与支持", "Data & help"], pages: [
    { id: "data", label: ["数据管理", "Data"], icon: "folder-open", kind: "support", keywords: "数据位置 日志 配置 旧版 清空 备份" },
    { id: "help", label: ["帮助", "Help"], icon: "file", kind: "support", keywords: "文档 命令 快捷键 docs" },
    { id: "about", label: ["关于与更新", "Updates"], icon: "refresh", kind: "support", keywords: "版本 更新 下载 version" }
  ] }
];
const TEXT_ACTIONS_PAGE: Page = { id: "textActions", label: ["文本操作", "Text actions"], icon: "text", kind: "feature", keywords: "超级菜单 文本菜单 规则 正则 翻译 rules text menu" };
const PAGES = [...GROUPS.flatMap((group) => group.pages), TEXT_ACTIONS_PAGE];

const FIELDS: Field[] = [
  { id: "startup", page: "global", label: ["开机自启", "Start at login"], kind: "toggle", value: true },
  { id: "admin", page: "global", label: ["以管理员身份运行", "Run as admin"], kind: "toggle", value: true },
  { id: "theme", page: "global", label: ["界面主题", "Theme"], kind: "choice", value: "system", options: [["跟随系统", "System"], ["浅色", "Light"], ["深色", "Dark"]] },
  { id: "tray", page: "home", label: ["显示托盘图标", "Tray icon"], kind: "toggle", value: true },
  { id: "closeMain", page: "home", label: ["关闭主界面时", "When closing main window"], kind: "choice", value: "tray", options: [["缩小到托盘", "Minimize to tray"], ["退出程序", "Exit"]] },
  { id: "hotkey", page: "trigger", label: ["鼠标中键打开剪贴板", "Middle click opens clipboard"], kind: "toggle", value: true },
  { id: "edge", page: "trigger", label: ["贴边自动展开", "Expand at screen edge"], kind: "toggle", value: false },
  { id: "digits", page: "quickPaste", label: ["数字键粘贴", "Number-key paste"], kind: "toggle", value: true },
  { id: "plain", page: "quickPaste", label: ["默认粘贴为纯文本", "Paste plain text"], kind: "toggle", value: false },
  { id: "historyLimit", page: "clip", label: ["历史记录上限", "History limit"], kind: "number", value: 2000 },
  { id: "clipListFontSizePx", page: "clip", label: ["列表字体大小", "List font size"], kind: "number",
    value: CLIP_LIST_FONT_SIZE.default, min: CLIP_LIST_FONT_SIZE.min, max: CLIP_LIST_FONT_SIZE.max },
  { id: "images", page: "clip", label: ["记录图片", "Record images"], kind: "toggle", value: true },
  { id: "syncEnabled", page: "devices", label: ["剪贴板同步", "Clipboard sync"], kind: "toggle", value: true },
  { id: "syncImages", page: "devices", label: ["同步图片", "Sync images"], kind: "toggle", value: true },
  { id: "panelFollow", page: "panel", label: ["面板跟随鼠标", "Panel follows pointer"], kind: "toggle", value: true },
  { id: "record", page: "explorer", label: ["记录资源管理器历史", "Record folder history"], kind: "toggle", value: true },
  { id: "reopen", page: "explorer", label: ["重开菜单显示数量", "Folders in Reopen"], kind: "number", value: 10 }
];

const HELP_ARTICLES: { id: string; title: Copy; summary: Copy }[] = [
  { id: "start", title: ["快速上手", "Getting started"], summary: ["打开剪贴板、收藏与超级面板的常用方式。", "Common ways to open clipboard, favorites and panels."] },
  { id: "keys", title: ["快捷键与数字粘贴", "Shortcuts & number paste"], summary: ["列表、编辑与便捷粘贴中的键盘操作。", "Keyboard use in the list, editor and quick paste."] },
  { id: "menu", title: ["超级菜单", "Super menu"], summary: ["文件、窗口、文本与书签菜单的触发和配置。", "Triggers and setup for file, window, text and bookmark menus."] },
  { id: "commands", title: ["命令参考", "Command reference"], summary: ["Quicker 动作可调用的全部命令与参数。", "All commands and parameters callable from Quicker actions."] }
];

const normalizePage = (id: string): string => ["lan", "deviceSync"].includes(id) ? "devices" : id;

export function GpuiAlignmentMainHubStage({ language, initialPage = "home", onPage, onOpenClipboard }: {
  language: Language; initialPage?: string; onPage?: (id: string) => void; onOpenClipboard?: () => void;
}): JSX.Element {
  const copy = (value: Copy) => value[language === "en" ? 1 : 0];
  const [selected, setSelected] = useState(PAGES.some((page) => page.id === normalizePage(initialPage)) ? normalizePage(initialPage) : "home");
  const [query, setQuery] = useState("");
  const [values, setValues] = useState<Record<string, boolean | number | string>>({});
  const [menuValues, setMenuValues] = useState<SuperMenuPreviewValues>({});
  const [menuAnchor, setMenuAnchor] = useState<SuperMenuAnchorRequest>({ id: "general", generation: 0 });
  const [folders, setFolders] = useState(["D:\\Work\\Projects", "D:\\Work\\References"]);
  const [deviceSync, setDeviceSync] = useState(createDeviceSyncSettingsPreviewState);
  const [accountPreview, setAccountPreview] = useState(false);
  const [favoritesSync, setFavoritesSync] = useState<"off" | "on" | "paused">("off");
  const [confirmMerge, setConfirmMerge] = useState(false);
  const [article, setArticle] = useState("start");
  const [toast, setToast] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const bodyRef = useRef<HTMLElement>(null);
  useEffect(() => { if (PAGES.some((page) => page.id === normalizePage(initialPage))) setSelected(normalizePage(initialPage)); }, [initialPage]);
  useEffect(() => { bodyRef.current?.scrollTo({ top: 0 }); }, [selected]);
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
  const fieldHits = needle ? FIELDS.filter((field) => [copy(field.label), field.id].join(" ").toLocaleLowerCase().includes(needle)) : [];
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
    <div className="settings-preview-field-title"><label htmlFor={`hub-${field.id}`}>{copy(field.label)}</label></div>
    {field.kind === "toggle" ? <button id={`hub-${field.id}`} type="button" role="switch" aria-checked={Boolean(value(field))}
      className={`settings-preview-switch${value(field) ? " is-on" : ""}`} onClick={() => setValue(field.id, !value(field))}><span /></button>
      : field.kind === "number" ? <input id={`hub-${field.id}`} className="settings-preview-number" type="number" min={field.min ?? 1} max={field.max}
        onBlur={(event) => {
          if (field.min == null || field.max == null) return;
          const n = event.target.valueAsNumber;
          setValue(field.id, Number.isFinite(n) ? Math.min(field.max, Math.max(field.min, Math.round(n))) : field.value);
        }}
        value={Number(value(field))} onChange={(event) => setValue(field.id, Number(event.target.value))} />
      : <div className="main-hub-segment" role="radiogroup" aria-label={copy(field.label)}>{field.options!.map((option, index) => {
        const id = index === 0 ? (field.id === "theme" ? "system" : "tray") : field.id === "theme" ? (index === 1 ? "light" : "dark") : "exit";
        return <button key={id} type="button" role="radio" aria-checked={value(field) === id} onClick={() => setValue(field.id, id)}>{copy(option)}</button>;
      })}</div>}
  </div>;
  const card = (title: Copy, rows: ReactNode, extra?: ReactNode) => <section className="settings-preview-group">
    <h2>{copy(title)}</h2>{extra}<div className="settings-preview-card">{rows}</div>
  </section>;
  const fieldsCard = (title: Copy, id: string) => card(title, FIELDS.filter((field) => field.page === id).map(fieldRow));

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
            title={accountPreview ? undefined : copy(["可在浏览器中登录或用邮箱注册。登录不会自动上传剪贴板内容。", "Sign in or register by email in your browser. Signing in does not upload your clipboard."])}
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
        ["clipboard", ["剪贴板", "Clipboard"], ["查看与粘贴历史", "Browse and paste history"], () => launch(copy(["剪贴板", "Clipboard"]))],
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
    {card(["窗口行为", "Window"], FIELDS.filter((field) => field.page === "home").map(fieldRow))}
    {card(["程序管理", "App"], <>
      <div className="settings-preview-row"><span>{copy(["从 Quicker 打开剪贴板", "Open clipboard from Quicker"])}</span><span className="main-hub-muted">{copy(["已连接，可以使用", "Connected and ready"])}</span></div>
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

  const data = () => <>
    {card(["数据位置", "Data folder"], <>
      <div className="settings-preview-row"><span>{copy(["当前生效", "Current"])}</span><code className="main-hub-path">%LOCALAPPDATA%\ClipHostRust\data</code></div>
      <div className="settings-preview-row"><span className="main-hub-muted">{copy(["保存后可能需重启，不会自动迁移已有数据。", "A restart may be required. Existing data stays in place."])}</span>
        <span className="main-hub-actions"><button type="button">{copy(["浏览", "Browse"])}</button><button type="button">{copy(["恢复默认", "Reset default"])}</button></span></div>
    </>)}
    {card(["打开", "Open"], <div className="settings-preview-row"><span>{copy(["数据、日志与配置目录", "Data, log and config folders"])}</span>
      <span className="main-hub-actions"><button type="button">{copy(["打开数据", "Open data"])}</button><button type="button">{copy(["日志", "Logs"])}</button><button type="button">{copy(["配置", "Config"])}</button></span></div>)}
    {card(["旧版数据", "Legacy data"], <div className="settings-preview-row"><span className="main-hub-muted">{copy(["未检测到旧版数据库。", "No legacy database detected."])}</span><span /></div>)}
    {card(["剪贴板维护", "History cleanup"], <div className="settings-preview-row"><span>{copy(["清空历史记录", "Clear history"])}</span>
      <span className="main-hub-actions"><button type="button">{copy(["清空非置顶", "Clear unpinned"])}</button><button type="button" className="is-danger">{copy(["清空全部", "Clear all"])}</button></span></div>)}
  </>;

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
    {fieldHits.length > 0 && <section><h3>{copy(["设置项", "Settings"])}</h3>{fieldHits.map((field) => <button key={field.id} type="button" onClick={() => open(field.page)}>
      <NextIcon name="sliders" /><span>{copy(field.label)}</span><small>{copy(PAGES.find((item) => item.id === field.page)!.label)}</small></button>)}</section>}
    {articleHits.length > 0 && <section><h3>{copy(["帮助", "Help"])}</h3>{articleHits.map((item) => <button key={item.id} type="button" onClick={() => { open("help"); setArticle(item.id); }}>
      <NextIcon name="file" /><span>{copy(item.title)}</span><small>{copy(item.summary)}</small></button>)}</section>}
  </div>;

  const body = (): ReactNode => {
    if (needle) return results();
    switch (page.id) {
      case "home": return home();
      case "devices": return <GpuiAlignmentLanStage scenario="ready" settingsOnly settingsContent={
        <GpuiDeviceSyncSettingsPreview language={language} value={deviceSync} onChange={setDeviceSync} showDevices={false} />
      } />;
      case "textActions": return <div className="main-hub-subpage">
        <nav className="main-hub-breadcrumb" aria-label={copy(["设置位置", "Settings location"])}>
          <button type="button" onClick={() => { open("menu"); setMenuAnchor((current) => ({ id: "text-actions", generation: current.generation + 1 })); }}>{copy(["超级菜单", "Super menu"])}</button>
          <NextIcon name="chevron-right" size={12} /><span>{copy(TEXT_ACTIONS_PAGE.label)}</span>
        </nav>
        <GpuiAlignmentTextActionsStage initialMode="manage" />
      </div>;
      case "global": return <>{fieldsCard(["系统", "System"], "global")}</>;
      case "explorer": return <GpuiAlignmentReopenStage language={language} initialMode="manage" embedded onFileMenuSettings={() => {
        open("menu"); setMenuAnchor((current) => ({ id: "files", generation: current.generation + 1 }));
      }} />;
      case "menu": return <GpuiSuperMenuSettingsPreview language={language} query="" anchorRequest={menuAnchor} values={menuValues}
        folders={folders} onFolders={setFolders} onValue={(id, next) => setMenuValues((current) => ({ ...current, [id]: next }))} onTrigger={() => open("trigger")} onManageTextActions={() => open("textActions")} />;
      case "data": return data();
      case "help": return help();
      case "about": return <GpuiUpdateSettingsPreview language={language} />;
      default: return fieldsCard(page.label, page.id);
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
      <span className="settings-preview-saved"><i className="main-hub-dot" />{copy(["修改后自动保存", "Auto-saved"])}</span>
      <span /><button type="button" disabled>{copy(["撤销修改", "Undo"])}</button>
    </footer> : null}
    {toast && <div className="main-hub-toast" role="status">{toast}</div>}
  </section>;
}
