import { useEffect, useMemo, useRef, useState, useSyncExternalStore, type CSSProperties, type PointerEvent as ReactPointerEvent } from "react";
import { useLocation, useNavigationType, useSearchParams } from "react-router-dom";
import tokens from "../../../ui-design/clip-main.tokens.json";
import fixture from "../../../ui-design/clip-main.fixture.json";
import phraseFixture from "../../../ui-design/phrase-column.fixture.json";
import "./GpuiAlignmentPage.css";
import { FavoritePreviewProvider } from "./gpuiFavoritePreview";
import { GpuiAlignmentFavoritesStage, LAYOUTS, type Layout } from "./GpuiAlignmentFavoritesStage";
import { GpuiAlignmentPanelStage } from "./GpuiAlignmentPanelStage";
import { GpuiAlignmentEditorStage } from "./GpuiAlignmentEditorStage";
import { GpuiAlignmentFilePreviewStage } from "./GpuiAlignmentFilePreviewStage";
import { GpuiAlignmentHoverPreviewStage } from "./GpuiAlignmentHoverPreviewStage";
import { GpuiAlignmentHoverPlacementStage } from "./GpuiAlignmentHoverPlacementStage";
import { GpuiAlignmentDragPreviewStage } from "./GpuiAlignmentDragPreviewStage";
import { GpuiAlignmentFilterEditorsStage } from "./GpuiAlignmentFilterEditorsStage";
import { GpuiAlignmentSettingsStage } from "./GpuiAlignmentSettingsStage";
import { GpuiAlignmentUnifiedSettingsStage } from "./GpuiAlignmentUnifiedSettingsStage";
import { GpuiAlignmentMainHubStage } from "./GpuiAlignmentMainHubStage";
import { GpuiAlignmentLanStage } from "./GpuiAlignmentLanStage";
import { DEFAULT_FILE_LAYOUT, GpuiAlignmentWindowMenuStage } from "./GpuiAlignmentWindowMenuStage";
import { GpuiAlignmentFavoriteSaveStage } from "./GpuiAlignmentFavoriteSaveStage";
import { GpuiAlignmentFavoritePickerStage } from "./GpuiAlignmentFavoritePickerStage";
import { GpuiAlignmentCeaBoxStage } from "./GpuiAlignmentCeaBoxStage";
import { GpuiAlignmentTextActionsStage } from "./GpuiAlignmentTextActionsStage";
import { GpuiAlignmentReopenStage } from "./GpuiAlignmentReopenStage";
import { GpuiAlignmentFileExplorerStage } from "./GpuiAlignmentFileExplorerStage";
import { GpuiAlignmentHistoryList } from "./GpuiAlignmentHistoryList";
import { GpuiAlignmentNextStage, NEXT_ICON_NAMES, NextIcon, nextStageStyle, type NextCategory } from "./GpuiAlignmentNextStage";
import { hasInlineHttpLink } from "./clipInlineLinkRender";

// Standalone design route: no host discovery or product commands. The LAN
// composer accepts pasted files and a fixed recent-copy sample.
const assetUrls = import.meta.glob<string>("../../../ui-design/assets/*", {
  eager: true,
  query: "?url",
  import: "default"
});

type Category = "all" | "text" | "image" | "file" | "url" | "top" | "code" | "wechat";
type PreviewState = "ready" | "empty" | "loading" | "error";
type FixtureItem = (typeof fixture.items)[number] & { subIndex: number };
type IconName = keyof typeof tokens.icons;
type VariableStyle = CSSProperties & Record<`--gpui-${string}`, string | number>;

const themeModes = [
  { value: "light", label: "浅色" }, { value: "dark", label: "深色" }, { value: "system", label: "跟随系统" }
] as const;
const systemThemeQuery = "(prefers-color-scheme: dark)";
function subscribeSystemTheme(onChange: () => void): () => void {
  const media = window.matchMedia(systemThemeQuery);
  media.addEventListener("change", onChange);
  return () => media.removeEventListener("change", onChange);
}
const systemPrefersDark = () => window.matchMedia(systemThemeQuery).matches;

const categories: readonly { id: Category; label: string; icon: IconName }[] = [
  { id: "all", label: "默认", icon: "all" },
  { id: "text", label: "文本", icon: "text" },
  { id: "image", label: "图片", icon: "image" },
  { id: "file", label: "文件", icon: "file" },
  { id: "url", label: "网址", icon: "link" },
  { id: "top", label: "置顶", icon: "pin" }
];

// Proposal order: fixed entries first, then content types, then one sample process preset.
const nextCategories: readonly NextCategory[] = [
  { id: "all", label: "默认", icon: "all", fixed: true },
  { id: "top", label: "置顶", icon: "pin-top", fixed: true },
  { id: "text", label: "文本", icon: "text" },
  { id: "image", label: "图片", icon: "image" },
  { id: "file", label: "文件", icon: "file" },
  { id: "url", label: "网址", icon: "link" },
  { id: "code", label: "代码", icon: "code" },
  { id: "wechat", label: "WeChat", icon: "all", process: true }
];

function assetUrl(name: string): string {
  return assetUrls[`../../../ui-design/assets/${name}`] ?? "";
}

function Icon({ name, size = tokens.layout.iconSize }: { name: IconName; size?: number }): JSX.Element {
  const url = assetUrl(tokens.icons[name]);
  return <span className="gpui-align-icon" aria-hidden style={{
    width: size,
    height: size,
    maskImage: `url("${url}")`,
    WebkitMaskImage: `url("${url}")`
  }} />;
}

function buildItems(stress: boolean, samples = fixture.items): FixtureItem[] {
  const rows = stress
    ? Array.from({ length: fixture.stress.count }, (_, index) => {
        const base = samples[(index + fixture.stress.seed) % samples.length];
        return { ...base, id: `${base.id}-stress-${index}`, subIndex: index };
      })
    : samples.map((item, index) => ({ ...item, subIndex: index }));
  return rows.sort((a, b) => Number(b.isTop) - Number(a.isTop)
    || b.createTime.localeCompare(a.createTime) || a.subIndex - b.subIndex);
}

function matchesCategory(item: FixtureItem, category: Category): boolean {
  switch (category) {
    case "code":
    case "text": return item.kind === "TextClipItem" || item.kind === "HtmlClipItem";
    case "image": return item.kind === "ImageClipItem";
    case "file": return item.kind === "FileClipItem";
    case "url": return ["TextClipItem", "HtmlClipItem", "QQRichTextItem", "LinkClipItem"].includes(item.kind)
      && (hasInlineHttpLink(item.text) || (typeof item.title === "string" && hasInlineHttpLink(item.title)));
    case "top": return item.isTop;
    default: return true;
  }
}

function readDimension(value: string | null, fallback: number): number {
  const parsed = Number(value);
  return value != null && Number.isFinite(parsed) && parsed >= 240 && parsed <= 1600
    ? parsed : fallback;
}

export function GpuiAlignmentPage(): JSX.Element {
  const [params, setParams] = useSearchParams();
  const location = useLocation();
  const navigationType = useNavigationType();
  const themeMode = params.get("theme") === "system" ? "system" : params.get("theme") === "dark" ? "dark" : "light";
  const systemDark = useSyncExternalStore(subscribeSystemTheme, systemPrefersDark, () => false);
  const theme = themeMode === "system" ? (systemDark ? "dark" : "light") : themeMode;
  const editorView = params.get("view") === "editor";
  const filePreviewView = params.get("view") === "file-preview";
  const hoverPreviewView = params.get("view") === "hover-preview";
  const hoverPlacementView = params.get("view") === "hover-placement";
  const filterEditorsView = params.get("view") === "filter-editors";
  const dragPreviewView = params.get("view") === "drag-preview";
  // Self-contained hover stages draw their own desktop and list window.
  const mediaStageView = filePreviewView || hoverPreviewView || hoverPlacementView || filterEditorsView || dragPreviewView;
  const settingsView = params.get("view") === "settings";
  // Unified GPUI / Legacy WPF settings design (reference for both native implementations).
  const unifiedSettingsView = params.get("view") === "unified-settings";
  const mainHubView = params.get("view") === "main";
  const lanView = params.get("view") === "lan";
  const standaloneLanView = lanView && params.get("lanLayout") === "standalone";
  const dockedLanView = lanView && !standaloneLanView;
  const windowMenuView = params.get("view") === "super-menu";
  const favoriteSaveView = params.get("view") === "favorite-save";
  const ceaboxView = params.get("view") === "ceabox";
  const textActionsView = params.get("view") === "text-actions";
  const reopenView = params.get("view") === "reopen";
  const fileExplorerView = params.get("view") === "file-explorer";
  const fileMenuBrowserView = windowMenuView && (params.get("fileLayout") ?? (params.get("menuCategory") === "file" ? DEFAULT_FILE_LAYOUT : "menu")) !== "menu";
  const textActionsManage = params.get("mode") === "manage";
  const favoriteHoverView = params.get("favoriteInteraction") !== "click";
  const lanScenario = (["ready", "unpaired", "disabled", "error"] as const)
    .find((value) => value === params.get("lanScenario")) ?? "ready";
  const settingsLanguage = params.get("lang") === "en" ? "en" : "zh";
  const translatedCategories = settingsLanguage === "en" ? nextCategories.map((item) => ({ ...item,
    label: ({ all: "Default", top: "Pinned", text: "Text", image: "Images", file: "Files", url: "URLs", code: "Code" } as Record<string, string>)[item.id] ?? item.label
  })) : nextCategories;
  // Keep the previous GPUI chrome for comparison with the confirmed design.
  const phraseProposal = params.get("view") === "clipboard-phrases";
  const next = phraseProposal || ceaboxView || editorView || params.get("variant") !== "legacy";
  const titlebarSearch = phraseProposal || (next && params.get("variant") !== "current");
  const paused = params.get("paused") === "1";
  const favoritesView = params.get("view") === "favorites";
  const panelView = params.get("view") === "panel";
  const splitHistory = next && (phraseProposal ? params.get("phrases") !== "0"
    : (!params.get("view") || params.get("view") === "clipboard") && params.get("phrases") === "1");
  const favoritesLayout: Layout = LAYOUTS.find(([id]) => id === params.get("layout"))?.[0] ?? "sidebar-list";
  const category: Category = (next ? nextCategories : categories).some((item) => item.id === params.get("type"))
    ? params.get("type") as Category : "all";
  const routeQuery = params.get("query") ?? "";
  // Router replacements are transitions, not synchronous input state. Reading
  // their delayed echoes back into a controlled input breaks IME ranges.
  const [ceaboxQuery, setCeaBoxQuery] = useState(routeQuery);
  const ceaboxQueryRef = useRef(routeQuery);
  const previousCeaBoxView = useRef(ceaboxView);
  useEffect(() => {
    const entered = ceaboxView && !previousCeaBoxView.current;
    previousCeaBoxView.current = ceaboxView;
    if (ceaboxView && (entered || navigationType === "POP")) {
      ceaboxQueryRef.current = routeQuery;
      setCeaBoxQuery(routeQuery);
    }
  }, [ceaboxView, routeQuery, navigationType, location.key]);
  const query = ceaboxView ? ceaboxQuery : routeQuery;
  const stress = params.get("stress") === "1";
  const bare = params.get("bare") === "1";
  const stateValue = params.get("state");
  const previewState: PreviewState = stateValue === "empty" || stateValue === "loading" || stateValue === "error"
    ? stateValue : "ready";
  const keyboardHintEnabled = params.get("keyboardHint") === "1";
  const keyboardHintStyle = params.get("keyboardHintStyle") === "titlebar" ? "titlebar" as const : "rows" as const;
  const updateHintAvailable = params.get("updateHint") === "available";
  const keyboardScenario = (["active", "external", "typing", "search", "editing", "folded"] as const)
    .find((value) => value === params.get("keyboardScenario")) ?? "active";
  const minWidth = splitHistory ? 480 : unifiedSettingsView ? tokens.unifiedSettings.minWidth : fileMenuBrowserView ? tokens.fileBrowserProposal.minWidth : fileExplorerView ? tokens.fileBrowserProposal.minWidth : reopenView ? 640 : textActionsView ? (textActionsManage ? 560 : 440) : ceaboxView ? tokens.ceaboxProposal.minWidth : favoriteSaveView ? 320 : windowMenuView ? tokens.windowMenuProposal.minWidth : mainHubView ? 640 : settingsView ? tokens.settings.minWidth : standaloneLanView ? 560 : 300;
  const minHeight = unifiedSettingsView ? tokens.unifiedSettings.minHeight : fileMenuBrowserView ? tokens.fileBrowserProposal.minHeight + 164 : fileExplorerView ? tokens.fileBrowserProposal.minHeight : reopenView ? 480 : textActionsView ? (textActionsManage ? 480 : 420) : ceaboxView ? tokens.ceaboxProposal.minHeight : favoriteSaveView ? 400 : windowMenuView ? tokens.windowMenuProposal.minHeight : mainHubView ? 480 : settingsView ? tokens.settings.minHeight : lanView ? tokens.lanDockProposal.minHeight : 250;
  const paramWidth = Math.max(splitHistory || unifiedSettingsView || fileExplorerView || reopenView || textActionsView || ceaboxView || settingsView || mainHubView || lanView || windowMenuView || favoriteSaveView ? minWidth : 0,
    readDimension(params.get("width"), splitHistory || phraseProposal ? 560 : unifiedSettingsView ? tokens.unifiedSettings.width : fileMenuBrowserView ? tokens.fileBrowserProposal.menuWidth : fileExplorerView ? tokens.fileBrowserProposal.width : reopenView ? 840 : textActionsView ? (textActionsManage ? 940 : 560) : ceaboxView ? tokens.ceaboxProposal.width : favoriteSaveView ? (favoriteHoverView ? 760 : 420) : windowMenuView ? tokens.windowMenuProposal.width : mainHubView ? 900 : settingsView ? tokens.settingsNavigationProposal.width : standaloneLanView ? 900 : tokens.window.width));
  const paramHeight = Math.max(unifiedSettingsView || fileExplorerView || reopenView || textActionsView || ceaboxView || settingsView || mainHubView || lanView || windowMenuView || favoriteSaveView ? minHeight : 0,
    readDimension(params.get("height"), phraseProposal ? 600 : unifiedSettingsView ? tokens.unifiedSettings.height : fileMenuBrowserView ? tokens.fileBrowserProposal.menuHeight : fileExplorerView ? tokens.fileBrowserProposal.height : reopenView ? 600 : textActionsView ? (textActionsManage ? 660 : 500) : ceaboxView ? tokens.ceaboxProposal.height : favoriteSaveView ? (favoriteHoverView ? 520 : 560) : windowMenuView ? tokens.windowMenuProposal.height : mainHubView ? 640 : settingsView ? tokens.settingsNavigationProposal.height : tokens.window.height));
  // Live size while the window frame is being dragged; committed to the URL on release.
  const [liveSize, setLiveSize] = useState<{ width: number; height: number } | null>(null);
  const [windowOffset, setWindowOffset] = useState({ x: 0, y: 0 });
  const [moving, setMoving] = useState(false);
  const canvasRef = useRef<HTMLDivElement>(null);
  const moveSession = useRef<{
    pointerId: number; clientX: number; clientY: number; x: number; y: number;
    minX: number; maxX: number; minY: number; maxY: number;
  } | null>(null);
  const width = liveSize?.width ?? paramWidth;
  const height = liveSize?.height ?? paramHeight;

  const paramsWithCurrentQuery = (current: URLSearchParams) => {
    const next = new URLSearchParams(current);
    if (ceaboxView) {
      if (ceaboxQueryRef.current) next.set("query", ceaboxQueryRef.current); else next.delete("query");
    }
    return next;
  };
  const updateParam = (key: string, value: string) => {
    setParams((current) => {
      const next = paramsWithCurrentQuery(current);
      if (value) next.set(key, value); else next.delete(key);
      return next;
    }, { replace: true });
  };
  const updateCeaBoxQuery = (value: string, composing = false) => {
    ceaboxQueryRef.current = value;
    setCeaBoxQuery(value);
    if (!composing) updateParam("query", value);
  };
  const switchClipboardView = (view: "clipboard" | "favorites", folder?: string) => setParams((current) => {
    const next = new URLSearchParams(current);
    if (view === "favorites") {
      if (phraseProposal) next.set("fromPhrases", "1");
      next.set("view", "favorites");
      if (folder) next.set("favoriteFolder", folder); else next.delete("favoriteFolder");
    } else {
      if (phraseProposal || (favoritesView && next.get("fromPhrases") === "1")) next.set("view", "clipboard-phrases");
      else next.delete("view");
      next.delete("fromPhrases"); next.delete("favoriteFolder");
    }
    return next;
  }, { replace: true });
  const openWindowMenu = () => setParams((current) => {
    const next = new URLSearchParams(current);
    next.set("view", "super-menu"); next.delete("width"); next.delete("height");
    return next;
  }, { replace: true });
  const openMainSettings = (page: string) => setParams((current) => {
    const next = new URLSearchParams(current);
    next.set("view", "main"); next.set("mainPage", page);
    next.delete("width"); next.delete("height");
    return next;
  }, { replace: true });
  const updateNotice = updateHintAvailable ? {
    version: "0.31.31",
    onOpen: () => setParams((current) => {
      const next = new URLSearchParams(current);
      next.set("view", "settings"); next.set("settingsPage", "about"); next.set("updatePreview", "available");
      next.delete("width"); next.delete("height"); next.delete("bare");
      return next;
    }, { replace: true })
  } : undefined;
  const setKeyboardScenario = (scenario: "active" | "external" | "typing" | "search" | "editing" | "folded") => setParams((current) => {
    const next = new URLSearchParams(current);
    next.set("keyboardHint", "1"); next.set("keyboardScenario", scenario); next.delete("query");
    if (scenario === "editing") next.set("view", "editor");
    else if (next.get("view") === "editor") next.delete("view");
    return next;
  }, { replace: true });
  const keyboardPreview = keyboardHintEnabled ? {
    presentation: keyboardHintStyle,
    scenario: editorView ? "editing" as const : keyboardScenario,
    replayKey: Number(params.get("hintReplay")) || 0,
    onScenarioChange: setKeyboardScenario
  } : undefined;

  const syncSources = params.get("syncSources") === "1";
  const allItems = useMemo(() => {
    const rows = buildItems(stress, phraseProposal ? phraseFixture.history : fixture.items);
    return syncSources ? rows.map((item, index) => index < 2
      ? { ...item, sourceProcessName: index === 0 ? "ClipHost Device Sync" : "ClipHost Sync" }
      : item) : rows;
  }, [stress, syncSources, phraseProposal]);
  const items = useMemo(() => {
    if (previewState !== "ready") return [];
    const normalized = query.normalize("NFKC").trim().toLowerCase();
    return allItems.filter((item) => matchesCategory(item, category) && (!normalized
      || [item.title, item.text, ...item.filePaths].join("\n").normalize("NFKC").toLowerCase().includes(normalized)));
  }, [allItems, category, previewState, query]);
  const desiredSelection = params.get("selected") ?? fixture.selectedId;
  const selectedId = desiredSelection === "none" ? undefined
    : items.some((item) => item.id === desiredSelection) ? desiredSelection : items[0]?.id;

  const palette = tokens.themes[theme];
  const style: VariableStyle = {
    "--gpui-width": `${width}px`,
    "--gpui-height": `${height}px`,
    "--gpui-font-family": `"${tokens.typography.fontFamily}", "${tokens.typography.fallbackFontFamily}", sans-serif`,
    ...(next ? nextStageStyle() : {})
  };
  for (const [key, value] of Object.entries(palette)) style[`--gpui-${key}`] = value;
  for (const [key, value] of Object.entries(tokens.layout)) style[`--gpui-${key}`] = key === "textMaxLines" || key === "digitShortcutRows" ? value : `${value}px`;
  for (const [key, value] of Object.entries(tokens.typography)) {
    if (typeof value === "number") style[`--gpui-${key}`] = key === "lineHeight" || key === "textWeight" ? value : `${value}px`;
  }

  const startResize = (edge: "right" | "bottom" | "corner") => (event: ReactPointerEvent<HTMLSpanElement>) => {
    event.preventDefault();
    const handle = event.currentTarget;
    handle.setPointerCapture(event.pointerId);
    const start = { x: event.clientX, y: event.clientY, width, height };
    const clamp = (value: number, min: number) => Math.round(Math.min(1600, Math.max(min, value)));
    let latest = { width, height };
    const move = (moveEvent: PointerEvent) => {
      latest = {
        width: edge === "bottom" ? start.width : clamp(start.width + moveEvent.clientX - start.x, minWidth),
        height: edge === "right" ? start.height : clamp(start.height + moveEvent.clientY - start.y, minHeight)
      };
      setLiveSize(latest);
    };
    const end = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", end);
      handle.removeEventListener("pointercancel", end);
      setParams((current) => {
        const nextParams = paramsWithCurrentQuery(current);
        nextParams.set("width", String(latest.width));
        nextParams.set("height", String(latest.height));
        return nextParams;
      }, { replace: true });
      setLiveSize(null);
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", end);
    handle.addEventListener("pointercancel", end);
  };
  const setSize = (nextWidth: number, nextHeight: number) => setParams((current) => {
    const nextParams = paramsWithCurrentQuery(current);
    nextParams.set("width", String(nextWidth));
    nextParams.set("height", String(nextHeight));
    return nextParams;
  }, { replace: true });

  // Drag only caption space. Inputs keep caret placement and text selection;
  // this moves the fixture window within its canvas, never a real host HWND.
  const startMove = (event: ReactPointerEvent<HTMLDivElement>) => {
    const target = event.target as HTMLElement;
    const canvas = canvasRef.current;
    if (event.button !== 0 || !canvas || !target.closest(".next-titlebar, .gpui-align-titlebar, .settings-preview-caption, .lan-caption, .wt-caption, .ceabox-caption, .fe-titlebar")
      || target.closest("button, input, textarea, select, a, label, [contenteditable], .settings-preview-search")) return;
    const bounds = event.currentTarget.getBoundingClientRect();
    const area = canvas.getBoundingClientRect();
    moveSession.current = {
      pointerId: event.pointerId, clientX: event.clientX, clientY: event.clientY,
      ...windowOffset,
      minX: windowOffset.x + area.left - bounds.left,
      maxX: windowOffset.x + area.right - bounds.right,
      minY: windowOffset.y + area.top - bounds.top,
      maxY: windowOffset.y + area.bottom - bounds.bottom
    };
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    setMoving(true);
  };
  const moveWindow = (event: ReactPointerEvent<HTMLDivElement>) => {
    const session = moveSession.current;
    if (!session || session.pointerId !== event.pointerId) return;
    setWindowOffset({
      x: Math.min(session.maxX, Math.max(session.minX, session.x + event.clientX - session.clientX)),
      y: Math.min(session.maxY, Math.max(session.minY, session.y + event.clientY - session.clientY))
    });
  };
  const finishMove = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (moveSession.current?.pointerId !== event.pointerId) return;
    moveSession.current = null;
    setMoving(false);
    if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
  };

  const list = next ? <GpuiAlignmentHistoryList items={items} selectedId={selectedId} draggableItems={splitHistory}
    onSelected={(id) => updateParam("selected", id)} previewState={previewState} search={!!query} assetUrl={assetUrl} /> : (
    <ul className="gpui-align-list" role="listbox" aria-label="固定剪贴板样例">
      {items.map((item, index) => <li key={item.id} role="option" aria-selected={item.id === selectedId}
        className={`gpui-align-row${item.isTop ? " is-pinned" : ""}${item.id === selectedId ? " is-selected" : ""}`}
        tabIndex={0} onClick={() => updateParam("selected", item.id)}
        onKeyDown={(event) => { if (event.key === "Enter" || event.key === " ") { event.preventDefault(); updateParam("selected", item.id); } }}
        title={item.text} data-fixture-id={item.id}>
        {item.kind === "ImageClipItem" && item.thumbnail
          ? <img className="gpui-align-thumbnail" src={assetUrl(item.thumbnail.asset)} alt={item.thumbnail.label}
              width={item.thumbnail.width} height={item.thumbnail.height} />
          : item.kind === "FileClipItem"
            ? <div className="gpui-align-files">{item.filePaths.map((path) => <span key={path} className="gpui-align-file-chip" title={path}>
                <Icon name="file" /><span>{path.split(/[\\/]/).pop()}</span><span className="gpui-align-file-open">打开</span>
              </span>)}</div>
            : <div className="gpui-align-text">{item.text}</div>}
        {next
          // Proposal: only rows reachable by digit keys show an index; pinned rows show a pin mark.
          ? <span className="gpui-align-index next-row-meta">
              {item.isTop && <span className="next-row-pin" title="已置顶"><NextIcon name="pin-top" size={12} /></span>}
              {index < tokens.layout.digitShortcutRows && <span>{index + 1}</span>}
            </span>
          : <span className="gpui-align-index">{index + 1}</span>}
        <div className="gpui-align-hover-actions" aria-label="条目操作">
          {([ ["paste", "粘贴"], ["pin", "置顶"], ["delete", "删除"] ] as const).map(([name, label]) =>
            <button key={name} type="button" aria-label={label} title={`${label}（设计样例）`} onClick={(event) => event.stopPropagation()}>
              {next ? <NextIcon name={name === "pin" ? "pin-top" : name} /> : <Icon name={name} size={14} />}
            </button>)}
        </div>
      </li>)}
      {items.length === 0 && <li className={`gpui-align-empty${previewState === "error" ? " is-error" : ""}`} role="presentation">
        {previewState === "loading" ? "加载中…" : previewState === "error" ? "错误：固定的设计验证错误样例" : "暂无剪贴板记录"}
      </li>}
    </ul>
  );

  return (
    <FavoritePreviewProvider><div className={`gpui-align-page${bare ? " gpui-align-page--bare" : ""}`} data-theme={theme} style={style}>
      {!bare && <div className="gpui-align-controls">
        <strong>GPUI 设计对齐</strong>
        <span>{ceaboxView ? "固定样例 · 仅预览" : lanView ? "本页演示 · 不连接剪贴板服务" : "固定样例 · 不连接剪贴板服务"}</span>
        <label>界面 <select value={phraseProposal ? "clipboard-phrases" : unifiedSettingsView ? "unified-settings" : fileExplorerView ? "file-explorer" : reopenView ? "reopen" : textActionsView ? "text-actions" : ceaboxView ? "ceabox" : favoriteSaveView ? "favorite-save" : hoverPreviewView ? "hover-preview" : hoverPlacementView ? "hover-placement" : dragPreviewView ? "drag-preview" : filterEditorsView ? "filter-editors" : filePreviewView ? "file-preview" : windowMenuView ? "super-menu" : lanView ? "lan" : mainHubView ? "main" : settingsView ? "settings" : editorView ? "editor" : panelView ? "panel" : favoritesView ? "favorites" : "clipboard"}
          onChange={(event) => updateParam("view", event.target.value === "clipboard" ? "" : event.target.value)}>
          <option value="clipboard">剪贴板</option><option value="favorites">收藏</option><option value="panel">独立面板</option><option value="editor">右侧编辑窗</option><option value="main">统一主界面 · 提案</option><option value="settings">设置</option><option value="unified-settings">统一设置 · GPUI/WPF 设计</option><option value="lan">局域网互传</option><option value="super-menu">超级菜单</option>
          <option value="clipboard-phrases">剪贴板与收藏常用语 · 双列提案</option>
          <option value="hover-preview">条目悬浮预览</option>
          <option value="hover-placement">悬浮预览位置 · 提案</option>
          <option value="drag-preview">条目拖出预览 · 提案</option>
          <option value="filter-editors">进程筛选与自定义分类 · 提案</option>
          <option value="file-preview">文件悬浮预览</option>
          <option value="favorite-save">收藏到目录</option>
          <option value="ceabox">CeaBox · 聚合搜索</option>
          <option value="text-actions">文本操作 · 管理与试用</option>
          <option value="reopen">重开 · 快捷窗与历史管理</option>
          <option value="file-explorer">文件 · 轻量资源管理器提案</option>
        </select></label>
        <div className="gpui-align-theme-control"><span>主题</span>
          <div className="gpui-align-theme-options" role="radiogroup" aria-label="主题" aria-orientation="horizontal"
            onKeyDown={(event) => {
              if (event.altKey || event.ctrlKey || event.metaKey) return;
              if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
              event.preventDefault();
              const index = themeModes.findIndex((mode) => mode.value === themeMode);
              const next = event.key === "Home" ? 0 : event.key === "End" ? themeModes.length - 1
                : (index + (event.key === "ArrowRight" ? 1 : -1) + themeModes.length) % themeModes.length;
              updateParam("theme", themeModes[next].value);
              event.currentTarget.querySelectorAll<HTMLButtonElement>("button")[next]?.focus();
            }}>
            {themeModes.map((mode) => <button key={mode.value} type="button" role="radio"
              aria-checked={themeMode === mode.value} tabIndex={themeMode === mode.value ? 0 : -1}
              title={mode.value === "system" ? `跟随系统，当前为${systemDark ? "深色" : "浅色"}` : mode.label}
              onClick={() => updateParam("theme", mode.value)}>{mode.label}</button>)}
          </div>
        </div>
        {(settingsView || mainHubView || reopenView) && <label>语言 <select value={settingsLanguage} onChange={(event) => updateParam("lang", event.target.value === "en" ? "en" : "")}>
          <option value="zh">中文</option><option value="en">English</option>
        </select></label>}
        {!fileExplorerView && !reopenView && !textActionsView && !ceaboxView && !favoriteSaveView && !mediaStageView && !windowMenuView && !lanView && !(settingsView || unifiedSettingsView || mainHubView) && !panelView && !editorView && !phraseProposal && <label>版式 <select value={titlebarSearch ? "titlebar-search" : next ? "current" : "legacy"}
          onChange={(event) => updateParam("variant", event.target.value === "titlebar-search" ? "" : event.target.value)}>
          <option value="titlebar-search">标题栏搜索</option><option value="current">上一版 GPUI</option><option value="legacy">旧版参考</option>
        </select></label>}
        {favoritesView && next && <label>布局 <select value={favoritesLayout}
          onChange={(event) => updateParam("layout", event.target.value === "sidebar-list" ? "" : event.target.value)}>
          {LAYOUTS.map(([id, text]) => <option key={id} value={id}>{text}</option>)}
        </select></label>}
        {next && !fileExplorerView && !reopenView && !textActionsView && !ceaboxView && !favoriteSaveView && !mediaStageView && !windowMenuView && !settingsView && !unifiedSettingsView && !panelView && <label>更新提示 <select
          value={updateHintAvailable ? "available" : "none"} onChange={(event) => updateParam("updateHint", event.target.value === "available" ? "available" : "")}>
          <option value="none">无更新</option><option value="available">发现新版本</option>
        </select></label>}
        {lanView && <label>场景 <select value={lanScenario} onChange={(event) => updateParam("lanScenario", event.target.value)}>
          <option value="ready">已配对 · 消息与传输</option><option value="unpaired">首次使用 · 尚未配对</option>
          <option value="disabled">互传未开启</option><option value="error">启动异常</option>
        </select></label>}
        {lanView && <label>布局 <select value={standaloneLanView ? "standalone" : "docked"} onChange={(event) => setParams((current) => {
          const next = new URLSearchParams(current);
          if (event.target.value === "standalone") next.set("lanLayout", "standalone"); else next.delete("lanLayout");
          next.delete("width"); next.delete("height"); return next;
        }, { replace: true })}><option value="docked">右侧贴附</option><option value="standalone">独立窗口 · 对照</option></select></label>}
        {favoriteSaveView && <label>交互 <select value={favoriteHoverView ? "hover" : "click"}
          onChange={(event) => updateParam("favoriteInteraction", event.target.value === "click" ? "click" : "")}>
          <option value="hover">悬停级联</option><option value="click">点击选择 · 旧方案对照</option>
        </select></label>}
        {next && !fileExplorerView && !reopenView && !textActionsView && !ceaboxView && !favoritesView && !panelView && !favoriteSaveView && !mediaStageView && !windowMenuView && !lanView && !(settingsView || unifiedSettingsView || mainHubView) && <>
          <label><input type="checkbox" checked={keyboardHintEnabled} onChange={(event) => updateParam("keyboardHint", event.target.checked ? "1" : "")} />数字键状态提示</label>
          {keyboardHintEnabled && <><label>提示位置 <select value={keyboardHintStyle} onChange={(event) => updateParam("keyboardHintStyle", event.target.value === "titlebar" ? "titlebar" : "rows")}>
            <option value="rows">条目序号</option><option value="titlebar">标题栏 · 旧方案对照</option>
          </select></label><label>提示场景 <select value={editorView ? "editing" : keyboardScenario} onChange={(event) => setKeyboardScenario(event.target.value as typeof keyboardScenario)}>
            <option value="active">数字粘贴中</option><option value="external">外部选择位置</option><option value="typing">外部输入已释放</option><option value="search">搜索中</option><option value="editing">编辑中</option><option value="folded">Fold 折叠</option>
          </select></label>{keyboardHintStyle === "titlebar" && <button type="button" className="keyboard-preview-replay" onClick={() => updateParam("hintReplay", String((Number(params.get("hintReplay")) || 0) + 1))}>重播首次提示</button>}</>}
        </>}
        {!fileExplorerView && !reopenView && !textActionsView && !ceaboxView && !favoriteSaveView && !mediaStageView && !windowMenuView && !lanView && !(settingsView || unifiedSettingsView || mainHubView) && <><label>状态 <select value={previewState} onChange={(event) => updateParam("state", event.target.value)}>
          <option value="ready">列表</option><option value="empty">空列表</option>
          <option value="loading">加载中</option><option value="error">错误</option>
        </select></label>
        <label><input type="checkbox" checked={stress} onChange={(event) => updateParam("stress", event.target.checked ? "1" : "")} />1000 条固定样例</label></>}
        {!mediaStageView && <span>{width} × {height} 逻辑像素</span>}
        <a href={`?${new URLSearchParams({ ...Object.fromEntries(paramsWithCurrentQuery(params)), bare: "1" })}`}>仅显示舞台</a>
        <small>{phraseProposal ? "在列表右上角「⋯」切换收藏侧栏。把左栏记录拖入右栏，即可收藏到提示的目录。" : fileExplorerView ? "轻量文件窗口提案 · 主页磁盘、常用位置与单层目录浏览；路径输入、前进后退、当前目录筛选均只操作固定样例，文件打开为演示。" : ceaboxView ? "固定样例，仅预览。" : favoriteSaveView ? (favoriteHoverView ? "当前收藏交互 · 单击星标直接收藏到总目录；悬停打开级联，点击目录直接收藏。移出星标与全部菜单 360ms 自动收起，搜索输入时保持。右键条目可试用菜单提案；仅操作固定样例。" : "旧方案对照 · 点击选择目录后明确保存，仅供比较；当前原生改用单击直接收藏与悬停级联。仅操作固定样例。") : windowMenuView ? "窗口菜单 · 单击切换、悬停操作、右键信息；底栏切换新提案／现行、按进程分组与可选缩略图，全部为固定样例。" : lanView ? "互传右侧贴附 · 点击左侧条目或拖入右侧会话直接发送，输入草稿保留。点击设备名称切换接收方；仅操作固定样例，刷新重置。" : mainHubView ? "设置布局提案 ·「跨设备」集中设备配对与剪贴板同步；互传消息在剪贴板右侧展开；文本操作收在「超级菜单」子项。顶部搜索检索页面、设置与帮助。仅操作固定样例。" : settingsView ? "设置布局提案 · 超级菜单为连续长页，顶部标签与分区标题联动；中英文单行导航与搜索焦点预览。只操作固定样例，打开菜单、目录选择和文本管理为视觉参考，不保存到产品。" : editorView ? "当前 GPUI 基线 · 编辑与保存仅操作本页固定样例。" : "搜索为样例文字包含筛选；产品模糊搜索由 Rust 核心验证。按钮仅作视觉参考。"}</small>
      </div>}

      {(() => {
        const stage = (
          fileExplorerView ? <GpuiAlignmentFileExplorerStage />
          : reopenView ? <GpuiAlignmentReopenStage language={settingsLanguage} initialMode={params.get("mode") === "menu" ? "menu" : "manage"} />
          : textActionsView ? <GpuiAlignmentTextActionsStage initialMode={textActionsManage ? "manage" : "use"} onModeChange={(mode) => setParams((current) => {
            const next = new URLSearchParams(current);
            if (mode === "manage") next.set("mode", mode); else next.delete("mode");
            next.delete("width"); next.delete("height"); return next;
          }, { replace: true })} />
                : ceaboxView ? <GpuiAlignmentCeaBoxStage query={query} onQuery={updateCeaBoxQuery} previewState={previewState} />
                : favoriteSaveView ? (favoriteHoverView ? <GpuiAlignmentFavoriteSaveStage /> : <GpuiAlignmentFavoritePickerStage />)
                : hoverPreviewView ? <GpuiAlignmentHoverPreviewStage />
                : hoverPlacementView ? <GpuiAlignmentHoverPlacementStage />
                : dragPreviewView ? <GpuiAlignmentDragPreviewStage assetUrl={assetUrl} />
                : filterEditorsView ? <GpuiAlignmentFilterEditorsStage />
                : filePreviewView ? <GpuiAlignmentFilePreviewStage />
                : windowMenuView ? <GpuiAlignmentWindowMenuStage />
                : standaloneLanView ? <GpuiAlignmentLanStage key={lanScenario} scenario={lanScenario} />
                : mainHubView ? <GpuiAlignmentMainHubStage language={settingsLanguage} initialPage={params.get("mainPage") ?? "home"}
                  onPage={(id) => updateParam("mainPage", id)} onOpenClipboard={() => setParams((current) => {
                    const next = new URLSearchParams(current); next.delete("view"); next.delete("width"); next.delete("height"); return next;
                  }, { replace: true })} />
                : unifiedSettingsView ? <GpuiAlignmentUnifiedSettingsStage />
                : settingsView ? <GpuiAlignmentSettingsStage language={settingsLanguage} initialPage={params.get("settingsPage") ?? "user"} initialQuery={params.get("settingsQuery") ?? ""} updateAvailable={params.get("updatePreview") === "available"} />
                : editorView || dockedLanView ? <GpuiAlignmentEditorStage key={editorView ? "editor" : "lan"} items={items} selectedId={selectedId}
                  initialPanel={dockedLanView ? "lan" : "editor"} lanScenario={lanScenario} onOpenConnections={() => openMainSettings("devices")}
                  onSelected={(id) => setParams((current) => {
                    const next = new URLSearchParams(current);
                    next.set("selected", id); next.delete("editorSample"); return next;
                  }, { replace: true })} width={width} height={height}
                  sampleId={params.get("editorSample") ?? ""} onSample={(id) => updateParam("editorSample", id)}
                  editorWidth={Math.max(tokens.editorDock.minWidth, Math.min(tokens.editorDock.maxWidth,
                    readDimension(params.get("editorWidth"), dockedLanView ? tokens.lanDockProposal.width : tokens.editorDock.width)))}
                  onEditorWidth={(value) => updateParam("editorWidth", String(value))}
                  onHeight={(value) => updateParam("height", String(value))} bare={bare} assetUrl={assetUrl}
                  renderClipboard={(preview) => <GpuiAlignmentNextStage categories={translatedCategories} category={category} titlebarSearch={titlebarSearch} keyboardPreview={keyboardPreview} updateNotice={updateNotice}
                    onCategory={(id) => updateParam("type", id === "all" ? "" : id)} query={query} onQuery={(value) => updateParam("query", value)}
                    filterActive={params.get("filter") === "1"} paused={paused} onPausedChange={(value) => updateParam("paused", value ? "1" : "")}
                    count={items.length} onView={switchClipboardView}
                    editorOpen={preview.editorOpen} onToggleEditor={preview.onToggleEditor} lanOpen={preview.lanOpen} onOpenLan={preview.onToggleLan} onOpenSuperMenu={openWindowMenu} onOpenSettings={() => openMainSettings("global")}
                    onClearSelection={() => updateParam("selected", "none")}>
                    <GpuiAlignmentHistoryList items={preview.items} selectedId={selectedId} onSelected={preview.onSelected}
                      onEdit={preview.onOpenEditor} draggableItems previewState={previewState} search={!!query} assetUrl={assetUrl} />
                  </GpuiAlignmentNextStage>} />
                : panelView ? <GpuiAlignmentPanelStage previewState={previewState} stress={stress} />
                : next && favoritesView ? <GpuiAlignmentFavoritesStage initialFolder={params.get("favoriteFolder") ?? "root"} paused={paused} layoutMode={favoritesLayout} titlebarSearch={titlebarSearch} updateNotice={updateNotice}
                onLayoutMode={(value) => updateParam("layout", value === "sidebar-list" ? "" : value)}
                  onPausedChange={(value) => updateParam("paused", value ? "1" : "")}
                  onView={switchClipboardView} />
                : next ? <GpuiAlignmentNextStage historyItems={items} categories={translatedCategories} category={category} titlebarSearch={titlebarSearch} keyboardPreview={keyboardPreview} updateNotice={updateNotice}
                  onCategory={(id) => updateParam("type", id === "all" ? "" : id)} query={query} onQuery={(value) => updateParam("query", value)}
                  filterActive={params.get("filter") === "1"} paused={paused} onPausedChange={(value) => updateParam("paused", value ? "1" : "")}
                  count={items.length} onView={switchClipboardView}
                  onToggleEditor={() => updateParam("view", "editor")} onOpenLan={() => updateParam("view", "lan")} onOpenSuperMenu={openWindowMenu}
                  phraseColumn={{ visible: splitHistory, onChange: (visible) => updateParam("phrases", visible ? "1" : phraseProposal ? "0" : "") }}
                  listSettingsInitiallyOpen={params.get("popup") === "list-settings"} onOpenSettings={() => openMainSettings("global")}
                  onClearSelection={() => updateParam("selected", "none")}>{list}</GpuiAlignmentNextStage> : (
                <section className="gpui-align-stage" data-gpui-alignment-stage aria-label="剪贴板设计舞台">
                  <header className="gpui-align-titlebar">
                    <nav className="gpui-align-nav" aria-label="剪贴板窗口导航">
                      {["剪贴板", "收藏", "设置", "帮助"].map((label) =>
                        <button key={label} type="button" className={label === fixture.title ? "is-active" : ""} aria-current={label === fixture.title ? "page" : undefined}>{label}</button>)}
                    </nav>
                    <span className="gpui-align-title-drag" />
                    <div className="gpui-align-window-actions">
                      {([ ["pin", "固定"], ["collapse", "折叠"], ["pause", "暂停监控"], ["close", "关闭"] ] as const).map(([name, label]) =>
                        <button key={name} type="button" aria-label={label} title={`${label}（设计样例）`}><Icon name={name} size={tokens.layout.chromeIconSize} /></button>)}
                    </div>
                  </header>

                  <div className="gpui-align-content">
                    <div className="gpui-align-search-row">
                      <div className="gpui-align-search">
                        <Icon name="search" size={tokens.layout.searchIconSize} />
                        <input aria-label="搜索剪贴板样例" placeholder="搜索剪贴板" value={query}
                          onChange={(event) => updateParam("query", event.target.value)} />
                        <button type="button" aria-label="筛选" title="筛选（设计样例）"><Icon name="filter" size={tokens.layout.actionIconSize} /></button>
                      </div>
                      <button className="gpui-align-edit-button" type="button" aria-label="内联编辑" title="内联编辑（设计样例）"><Icon name="edit" size={tokens.layout.actionIconSize} /></button>
                    </div>

                    <div className="gpui-align-categories" role="tablist" aria-label="剪贴板分类">
                      {categories.map((item) => <button key={item.id} type="button" role="tab" aria-selected={category === item.id}
                        className={`${category === item.id ? "is-active" : ""}${item.id === "top" ? " is-icon-only" : ""}`}
                        title={item.label} onClick={() => updateParam("type", item.id)}>
                        <Icon name={item.icon} />{item.id !== "top" && <span>{item.label}</span>}
                      </button>)}
                      <button type="button" className="gpui-align-add-process" aria-label="添加进程筛选" title="添加进程筛选（设计样例）"><Icon name="plus" /></button>
                      <button type="button" title="自定义分类标签（设计样例）">自定义</button>
                    </div>

                    {list}

                    <footer className="gpui-align-footer">
                      <span>{items.length} 条</span>
                      <button type="button" aria-label="添加" title="添加（设计样例）"><Icon name="plus" /></button>
                      <button type="button" aria-label="清空" title="清空（设计样例）"><Icon name="delete" /></button>
                      <span className="gpui-align-footer-spacer" />
                      <button type="button" aria-label="列表常用设置" title="列表常用设置（设计样例）"><Icon name="settings" /></button>
                    </footer>
                  </div>
                </section>
                )
        );
        if (bare || editorView || dockedLanView || mediaStageView) return stage;
        // Window preview: the stage sits on a desktop backdrop with the native
        // window's corner radius and shadow, with caption move and edge resize.
        return <div className="gpui-align-desktop">
          <div ref={canvasRef} className="gpui-align-preview-canvas">
            <div className={`gpui-align-window${liveSize ? " is-resizing" : ""}${moving ? " is-moving" : ""}`}
              style={{ transform: `translate(${windowOffset.x}px, ${windowOffset.y}px)` }}
              onPointerDown={startMove} onPointerMove={moveWindow} onPointerUp={finishMove}
              onPointerCancel={finishMove} onLostPointerCapture={finishMove}>
              {stage}
              <span className="gpui-align-resize gpui-align-resize--right" onPointerDown={startResize("right")} aria-hidden />
              <span className="gpui-align-resize gpui-align-resize--bottom" onPointerDown={startResize("bottom")} aria-hidden />
              <span className="gpui-align-resize gpui-align-resize--corner" onPointerDown={startResize("corner")} aria-hidden />
            </div>
          </div>
          <div className="gpui-align-window-sizes">
            <span>{width} × {height}</span>
            {(fileMenuBrowserView ? [[640, 640, "窄"], [1180, 784, "默认"], [1400, 900, "宽"]] as const : fileExplorerView ? [[640, 480, "窄"], [940, 620, "默认"], [1120, 720, "宽"]] as const
              : textActionsView ? (textActionsManage ? [[560, 600, "窄"], [940, 660, "默认"], [1080, 720, "宽"]] as const : [[440, 500, "窄"], [560, 500, "默认"], [680, 560, "宽"]] as const)
              : ceaboxView ? [[360, 510, "窄"], [680, 510, "默认"], [840, 510, "宽"]] as const
              : favoriteSaveView ? [[320, 520, "窄"], [favoriteHoverView ? 760 : 420, favoriteHoverView ? 520 : 560, "默认"], [favoriteHoverView ? 1024 : 760, 600, "宽"]] as const
              : windowMenuView ? [[440, 480, "窄"], [640, 480, "默认"], [760, 560, "宽"]] as const
              : lanView ? [[560, 560, "窄"], [900, 640, "默认"], [1080, 720, "宽"]] as const
              : mainHubView ? [[640, 560, "窄"], [900, 640, "默认"], [1080, 720, "宽"]] as const
              : unifiedSettingsView ? [[720, 560, "窄"], [960, 700, "默认"], [1200, 820, "宽"]] as const
              : settingsView ? [[560, 600, "窄"], [640, 600, "默认"], [780, 600, "宽"]] as const
              : splitHistory ? [[480, 560, "窄"], [560, 600, "参考图"], [760, 640, "宽"]] as const
              : [[320, 560, "窄"], [420, 640, "默认"], [560, 720, "宽"]] as const).map(([w, h, label]) =>
              <button key={label} type="button" className={w === width && h === height ? "is-active" : ""}
                onClick={() => setSize(w, h)}>{label} {w}</button>)}
          </div>
        </div>;
      })()}

      {!bare && !fileExplorerView && !textActionsView && !ceaboxView && !favoriteSaveView && !mediaStageView && !windowMenuView && !lanView && !(settingsView || unifiedSettingsView || mainHubView) && next && <section className="gpui-align-icon-gallery" aria-label="提案图标">
        <header>
          <strong>提案图标</strong>
          <span>16 × 16 网格 · 1 描边 · 横竖线落在 .5 像素；统一以 16 逻辑像素显示；与 GPUI 共用 ui-design/assets</span>
        </header>
        <ul>
          {NEXT_ICON_NAMES.map((name) => <li key={name}>
            <span className="gpui-align-icon-sizes"><NextIcon name={name} /><NextIcon name={name} size={32} /></span>
            <code>{name}</code>
          </li>)}
        </ul>
      </section>}

      {!bare && !fileExplorerView && !textActionsView && !ceaboxView && !favoriteSaveView && !mediaStageView && !windowMenuView && !lanView && !(settingsView || unifiedSettingsView || mainHubView) && <section className="gpui-align-icon-gallery" aria-label="共享图标">
        <header>
          <strong>共享图标</strong>
          <span>24 × 24 网格 · 1.75 描边 · 圆角端点；GPUI 与前端读取同一份 SVG</span>
        </header>
        <ul>
          {(Object.keys(tokens.icons) as IconName[]).map((name) => <li key={name} title={tokens.icons[name]}>
            <span className="gpui-align-icon-sizes">
              <Icon name={name} size={tokens.layout.iconSize} />
              <Icon name={name} size={tokens.layout.chromeIconSize} />
              <Icon name={name} size={24} />
            </span>
            <code>{name}</code>
          </li>)}
        </ul>
      </section>}
    </div></FavoritePreviewProvider>
  );
}
