import { useEffect, useId, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { createPortal } from "react-dom";
import tokens from "../../../ui-design/clip-main.tokens.json";
import { GpuiListSettingsPopover, initialListSettingsPreview } from "./GpuiListSettingsPopover";
import { CLIP_LIST_APPEARANCE_SIMPLE, CLIP_LIST_APPEARANCE_STANDARD } from "../core/clipListAppearanceConfig";
import { KeyboardPasteStatus } from "./KeyboardPasteHintPreview";
import { KeyboardPasteIndexContext } from "./KeyboardPasteIndexPreview";
import { GpuiPhraseColumn } from "./GpuiPhraseColumn";
import type { GpuiAlignmentHistoryListProps } from "./GpuiAlignmentHistoryList";

// Proposal stage for the reorganised clipboard chrome (2026-10-14). It reuses
// the alignment fixture but draws its own header, toolbar and footer with the
// shared 16 px icon set (looked up through `tokens.icons`, same keys as GPUI).
// Every tunable number and colour comes from the shared tokens (layout, themes,
// scrollbar); edit the JSON and Vite hot-reloads this stage. See ui-design/README.md.
const layout = tokens.layout;
const scrollbar = tokens.scrollbar;
const iconUrls = import.meta.glob<string>("../../../ui-design/assets/*.svg", {
  eager: true,
  query: "?url",
  import: "default"
});

export const NEXT_ICON_NAMES = [
  "search", "filter", "all", "pin-top", "text", "image", "file", "code", "pin", "gear", "cloud-download", "cloud",
  "collapse", "pause", "play", "close", "more", "plus", "delete", "panel-right", "sliders", "paste",
  "link", "folder-closed", "folder-open", "chevron-right", "sort", "layout-sidebar", "open-panel", "copy", "edit", "star", "tree", "list", "clipboard", "refresh", "chevron-left", "desktop", "laptop", "phone", "arrow-up", "arrow-down", "keyboard"
] as const satisfies readonly (keyof typeof tokens.icons)[];
export type NextIconName = (typeof NEXT_ICON_NAMES)[number];

export function NextIcon({ name, size = layout.iconSize }: { name: NextIconName; size?: number }): JSX.Element {
  const url = iconUrls[`../../../ui-design/assets/${tokens.icons[name]}`] ?? "";
  return <span className="gpui-align-icon" aria-hidden style={{
    width: size,
    height: size,
    maskImage: `url("${url}")`,
    WebkitMaskImage: `url("${url}")`
  }} />;
}

export type NextCategory = {
  id: string;
  label: string;
  icon: NextIconName;
  /** Fixed entries (默认 / 置顶) are always icon-only; their name lives in the tooltip. */
  fixed?: boolean;
  /** Process-filter presets keep their text and use a dashed chip. */
  process?: boolean;
};

type NextStageProps = {
  categories: readonly NextCategory[];
  category: string;
  onCategory: (id: string) => void;
  query: string;
  onQuery: (value: string) => void;
  filterActive: boolean;
  paused: boolean;
  onPausedChange: (paused: boolean) => void;
  count: number;
  onView: (view: StageView) => void;
  titlebarSearch: boolean;
  updateNotice?: TitlebarUpdateNotice;
  editorOpen?: boolean;
  onToggleEditor?: () => void;
  onOpenLan?: () => void;
  lanOpen?: boolean;
  onOpenSuperMenu?: () => void;
  listSettingsInitiallyOpen?: boolean;
  phraseColumn?: { visible: boolean; onChange: (visible: boolean) => void };
  onOpenSettings?: () => void;
  onClearSelection?: () => void;
  keyboardPreview?: {
    presentation?: "titlebar" | "rows";
    scenario: "active" | "external" | "typing" | "search" | "editing" | "folded";
    replayKey: number;
    onScenarioChange: (scenario: "active" | "external" | "typing" | "search" | "editing" | "folded") => void;
  };
  children: ReactNode;
  historyItems?: GpuiAlignmentHistoryListProps["items"];
};

export type StageView = "clipboard" | "favorites";

export type TitlebarUpdateNotice = { version: string; onApply: () => void };

function UpdateNotice({ version, onApply }: TitlebarUpdateNotice): JSX.Element {
  // Fixed preview only. GPUI uses the updater's phase and byte counts.
  const [started, setStarted] = useState<number | null>(null);
  const [elapsed, setElapsed] = useState(0);
  const busy = started !== null;
  useEffect(() => {
    if (started === null) return;
    const timer = window.setInterval(() => {
      const ms = performance.now() - started;
      if (ms < 6000) setElapsed(ms);
      else {
        window.clearInterval(timer);
        onApply();
      }
    }, 80);
    return () => window.clearInterval(timer);
  }, [started, onApply]);
  const percent = elapsed >= 480 && elapsed < 4480 ? Math.floor((elapsed - 480) / 40) : null;
  const hint = !busy ? "点击更新并重启" : percent !== null ? `正在下载更新 · ${percent}%`
    : elapsed < 480 ? "正在下载更新…" : elapsed < 5360 ? "正在校验更新包…" : "正在保存并重启更新…";
  const tooltipId = useId();
  const buttonRef = useRef<HTMLButtonElement>(null);
  const [tooltip, setTooltip] = useState<{ root: Element; top: number; right: number } | null>(null);
  const showTooltip = () => {
    const button = buttonRef.current;
    const root = button?.closest(".gpui-align-page");
    if (!button || !root) return;
    const rect = button.getBoundingClientRect();
    setTooltip({ root, top: Math.min(rect.bottom + 8, window.innerHeight - 74), right: Math.max(8, window.innerWidth - rect.right) });
  };
  useEffect(() => {
    if (!tooltip) return;
    const dismiss = () => setTooltip(null);
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault(); event.stopPropagation(); dismiss();
    };
    document.addEventListener("keydown", escape, true);
    window.addEventListener("scroll", dismiss, true);
    window.addEventListener("resize", dismiss);
    return () => {
      document.removeEventListener("keydown", escape, true);
      window.removeEventListener("scroll", dismiss, true);
      window.removeEventListener("resize", dismiss);
    };
  }, [tooltip]);
  return <span className="titlebar-update-notice" onMouseEnter={showTooltip}
    onMouseLeave={() => { if (document.activeElement !== buttonRef.current) setTooltip(null); }}>
    <button ref={buttonRef} type="button" className="titlebar-update-button" aria-label={busy ? hint : `更新到 ${version} 并重启`}
      aria-describedby={tooltip ? tooltipId : undefined} disabled={busy} onClick={() => setStarted(performance.now())}
      onFocus={showTooltip} onBlur={event => { if (!event.currentTarget.parentElement?.matches(":hover")) setTooltip(null); }}>
      {busy ? <svg className={percent === null ? "titlebar-update-spinner" : undefined} aria-hidden="true"
        width="18" height="18" viewBox="0 0 18 18" fill="none" stroke="currentColor" strokeWidth="2">
        <circle cx="9" cy="9" r="8" opacity=".32" />
        <circle cx="9" cy="9" r="8" pathLength="100" strokeDasharray={`${percent ?? 30} 100`}
          strokeLinecap="round" transform="rotate(-90 9 9)" />
      </svg> : <NextIcon name="cloud-download" size={layout.chromeIconSize} />}
    </button>
    {tooltip && createPortal(<span className="titlebar-update-tooltip" id={tooltipId} role="tooltip" style={{ top: tooltip.top, right: tooltip.right }}>
      <strong>{`新版本 ${version}`}</strong><span>{hint}</span>
    </span>, tooltip.root)}
  </span>;
}

type StageSearchProps = {
  view: StageView;
  query: string;
  onQuery: (value: string) => void;
  filterActive?: boolean;
  hidePlaceholder?: boolean;
  filterFirst?: boolean;
};

export function StageSearch({ view, query, onQuery, filterActive, hidePlaceholder = false, filterFirst = false }: StageSearchProps): JSX.Element {
  const searchRef = useRef<HTMLLabelElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const input = inputRef.current;
    const search = searchRef.current;
    if (!input || !search) return;
    const document = input.ownerDocument;
    const blurOutside = (event: PointerEvent) => {
      if (event.button === 0 && document.activeElement === input
        && event.target instanceof Node && !search.contains(event.target)) input.blur();
    };
    // Caption dragging prevents the browser's default focus change. Blur first,
    // without cancelling the pointer event or changing the current search text.
    document.addEventListener("pointerdown", blurOutside, true);
    return () => document.removeEventListener("pointerdown", blurOutside, true);
  }, []);

  const filterButton = view === "clipboard" && <button type="button" className={filterActive ? "has-filter" : ""}
    aria-label="筛选" title="筛选"><NextIcon name="filter" /></button>;

  return <label ref={searchRef} className="next-search">
    {filterFirst && filterButton}
    <input ref={inputRef} aria-label={view === "clipboard" ? "搜索剪贴板" : "搜索收藏"}
      placeholder={hidePlaceholder ? undefined : view === "clipboard" ? "搜索" : "搜索收藏"} value={query}
      onChange={(event) => onQuery(event.target.value)} />
    {!filterFirst && filterButton}
  </label>;
}

function RecordingToggle({ paused, onPausedChange }: {
  paused: boolean;
  onPausedChange: (paused: boolean) => void;
}): JSX.Element {
  return <button type="button" className={paused ? "is-warning" : ""} aria-pressed={paused}
    aria-label={paused ? "继续记录" : "暂停记录"} title={paused ? "继续记录" : "暂停记录"}
    onClick={() => onPausedChange(!paused)}>
    <NextIcon name={paused ? "play" : "pause"} />
  </button>;
}

/** Shared chrome; search is supplied only for the 2026-10-15 frontend proposal. */
export function NextTitlebar({ view, onView, paused, onPausedChange, search, keyboardHint, previewChrome, updateNotice }: {
  view: StageView;
  onView: (view: StageView) => void;
  paused: boolean;
  onPausedChange: (paused: boolean) => void;
  search?: StageSearchProps;
  keyboardHint?: ReactNode;
  updateNotice?: TitlebarUpdateNotice;
  previewChrome?: { pinned: boolean; folded: boolean; onPin: () => void; onFold: () => void; onHide: () => void };
}): JSX.Element {
  const headerRef = useRef<HTMLElement>(null);
  const [compact, setCompact] = useState(false);
  useLayoutEffect(() => {
    const header = headerRef.current;
    if (!header || !updateNotice) return;
    const measure = () => setCompact(header.clientWidth < 340);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(header);
    return () => observer.disconnect();
  }, [!!updateNotice]);
  return (
    <header ref={headerRef} className={`next-titlebar${search ? " next-titlebar--search" : ""}${search && view === "clipboard" ? " next-titlebar--history-search" : ""}${updateNotice && compact ? " next-titlebar--update-compact" : ""}`}>
      <nav className="next-views" aria-label="剪贴板视图">
        {([["clipboard", "剪贴板"], ["favorites", "收藏"]] as const).map(([id, label]) =>
          <button key={id} type="button" className={view === id ? "is-active" : ""}
            aria-label={label} title={label} aria-current={view === id ? "page" : undefined}
            onClick={() => onView(id)}>{search ? <NextIcon name={id === "clipboard" ? "clipboard" : "star"} /> : label}</button>)}
      </nav>
      {search ? <StageSearch {...search} hidePlaceholder filterFirst={view === "clipboard"} /> : <span className="gpui-align-title-drag" />}
      {search && <span className={`next-titlebar-drag${keyboardHint ? " next-titlebar-drag--keyboard" : ""}`}
        title={keyboardHint ? undefined : "拖动窗口（设计预览）"} aria-hidden={keyboardHint ? undefined : true}>{keyboardHint}</span>}
      <div className="next-window-actions">
        {!search && <RecordingToggle paused={paused} onPausedChange={onPausedChange} />}
        {!search && keyboardHint}
        {updateNotice && <UpdateNotice {...updateNotice} />}
        <button type="button" aria-label={previewChrome?.pinned ? "取消固定窗口" : "固定窗口"}
          title={previewChrome?.pinned ? "取消固定窗口" : "固定窗口"} aria-pressed={previewChrome?.pinned}
          className={previewChrome?.pinned ? "is-active" : undefined} onClick={previewChrome?.onPin}><NextIcon name="pin" /></button>
        {!search && <button type="button" aria-label="设置" title="设置（含帮助与关于）"><NextIcon name="gear" /></button>}
        <button type="button" aria-label={previewChrome?.folded ? "展开" : "折叠"} title={previewChrome?.folded ? "展开" : "折叠"} onClick={previewChrome?.onFold}><NextIcon name="collapse" /></button>
        <button type="button" aria-label="关闭" title="关闭" onClick={previewChrome?.onHide}><NextIcon name="close" /></button>
      </div>
    </header>
  );
}

export function GpuiAlignmentNextStage(props: NextStageProps): JSX.Element {
  const { categories, category, onCategory, query, onQuery, filterActive, paused, onPausedChange, count, onView, titlebarSearch, editorOpen, onToggleEditor, onOpenLan, onOpenSuperMenu, children } = props;
  const [menuOpen, setMenuOpen] = useState(false);
  const [draggedHistoryId, setDraggedHistoryId] = useState("");
  const [listSettings, setListSettings] = useState(initialListSettingsPreview);
  const appearance = listSettings.slot === "custom" ? listSettings.custom
    : listSettings.slot === "simple" ? CLIP_LIST_APPEARANCE_SIMPLE : CLIP_LIST_APPEARANCE_STANDARD;
  const [shown, setShown] = useState<boolean[]>(() => categories.map(() => true));
  const toolbarRef = useRef<HTMLDivElement>(null);
  const measureRef = useRef<HTMLDivElement>(null);
  const activeIndex = categories.findIndex((item) => item.id === category);
  const stageRef = useRef<HTMLElement>(null);
  const [previewPinned, setPreviewPinned] = useState(true);
  const [previewHidden, setPreviewHidden] = useState(false);
  const [previewSearchFocused, setPreviewSearchFocused] = useState(false);
  const [firstHintOpen, setFirstHintOpen] = useState(true);
  const preview = props.keyboardPreview;
  const split = !!props.phraseColumn?.visible;
  const previewFolded = preview?.scenario === "folded";
  const previewEditing = !!editorOpen || preview?.scenario === "editing";
  const inactiveReason = previewEditing ? "正在编辑，数字会输入编辑器。"
    : preview?.scenario === "typing" ? "已让出键盘。点击剪贴板内部或重新唤起后恢复数字粘贴。"
    : preview?.scenario === "external" && query ? "已有搜索条件，数字键粘贴暂停。外部输入不会改变搜索。"
    : previewSearchFocused || query ? "正在搜索，数字会输入搜索框。"
    : !listSettings.noFocus ? "无焦点模式已关闭。"
    : menuOpen ? "菜单已打开，数字键粘贴暂时暂停。"
    : count === 0 ? "当前没有可粘贴的条目。" : undefined;
  const keyboardActive = !!preview && !previewHidden && !inactiveReason;
  useEffect(() => {
    if (!preview) return;
    setPreviewHidden(false);
    if (preview.scenario === "search") {
      stageRef.current?.querySelector<HTMLInputElement>(".next-search input")?.focus();
    } else if (preview.scenario === "external" || preview.scenario === "typing") {
      stageRef.current?.querySelector<HTMLInputElement>(".next-search input")?.blur();
    }
  }, [preview?.scenario]);
  useEffect(() => {
    if (preview) setFirstHintOpen(true);
  }, [preview?.replayKey]);
  const rowHintPreview = preview?.presentation === "rows";
  const keyboardHint = preview && !rowHintPreview && !previewHidden && <KeyboardPasteStatus active={keyboardActive} inactiveReason={inactiveReason}
    expandedHint={firstHintOpen && previewPinned && keyboardActive} hintKey={preview.replayKey}
    onDismissHint={() => setFirstHintOpen(false)} />;
  const previewChrome = preview ? {
    pinned: previewPinned, folded: previewFolded,
    onPin: () => setPreviewPinned((current) => !current),
    onFold: () => preview.onScenarioChange(previewFolded ? "active" : "folded"),
    onHide: () => setPreviewHidden(true)
  } : undefined;

  // Only the window width decides what fits; focus and typing never reflow the
  // row (2026-10-14 feedback: switching chips to icons on focus felt odd).
  // Same rule as GPUI `visible_strip_entries`: reserve the active category,
  // then fill the rest in order; everything after the first miss goes to 「⋯」.
  useLayoutEffect(() => {
    const toolbar = toolbarRef.current;
    const measure = measureRef.current;
    if (!toolbar || !measure) return;
    const update = () => {
      const available = toolbar.clientWidth - (titlebarSearch ? 0 : layout.searchRestWidth + layout.toolbarGap)
        - layout.iconButtonSize - layout.toolbarGap - 4;
      const widths = Array.from(measure.children, (child) => (child as HTMLElement).offsetWidth);
      const gap = layout.chipGap;
      const next = widths.map((_, index) => index === activeIndex);
      let used = next.reduce((sum, on, index) => on ? sum + widths[index] + gap : sum, 0);
      for (let index = 0; index < widths.length; index += 1) {
        if (next[index]) continue;
        if (used + widths[index] > available) break;
        next[index] = true;
        used += widths[index] + gap;
      }
      setShown((current) => current.length === next.length && current.every((value, index) => value === next[index]) ? current : next);
    };
    update();
    const observer = new ResizeObserver(update);
    observer.observe(toolbar);
    return () => observer.disconnect();
  }, [categories, activeIndex, titlebarSearch]);

  const visible = categories.filter((_, index) => shown[index] ?? true);
  const overflow = categories.filter((_, index) => !(shown[index] ?? true));

  const chip = (item: NextCategory, measuring = false) => {
    const iconOnly = !!item.fixed;
    return <button key={item.id} type="button" role={measuring ? undefined : "tab"}
      tabIndex={measuring ? -1 : undefined}
      aria-selected={measuring ? undefined : category === item.id}
      className={["next-chip", category === item.id ? "is-active" : "", iconOnly ? "is-icon-only" : "", item.process ? "is-process" : ""].filter(Boolean).join(" ")}
      title={item.label} aria-label={item.label}
      onClick={measuring ? undefined : () => onCategory(item.id)}>
      {/* Content types read as text; icons appear only when the strip is compressed. */}
      {iconOnly && <NextIcon name={item.icon} />}
      {!iconOnly && <span>{item.label}</span>}
    </button>;
  };

  return (
    <section ref={stageRef} tabIndex={preview ? -1 : undefined}
      className={`gpui-align-stage next-stage${titlebarSearch ? " titlebar-search-stage" : ""}${previewFolded ? " keyboard-preview-folded" : ""}${previewHidden ? " keyboard-preview-hidden" : ""}`} data-gpui-alignment-stage aria-label="剪贴板设计舞台（新方案）"
      onFocusCapture={preview ? (event) => { if ((event.target as HTMLElement).matches(".next-search input")) setPreviewSearchFocused(true); } : undefined}
      onBlurCapture={preview ? (event) => { if ((event.target as HTMLElement).matches(".next-search input")) setPreviewSearchFocused(false); } : undefined}
      onPointerDown={preview ? (event) => { if (!(event.target as HTMLElement).closest("button,input,textarea,select,a,[contenteditable=true]")) stageRef.current?.focus({ preventScroll: true }); } : undefined}
      onKeyDown={preview ? (event) => {
        if (event.key === "Escape" && !menuOpen && !(event.target as HTMLElement).closest("input,textarea,[contenteditable=true]")) {
          event.stopPropagation(); setPreviewHidden(true);
        }
      } : undefined}
      data-phrase-column={split || undefined}
      onDragStart={split ? (event) => {
        if (!event.defaultPrevented) setDraggedHistoryId((event.target as HTMLElement).closest<HTMLElement>("[data-fixture-id]")?.dataset.fixtureId ?? "");
      } : undefined}
      onDragEnd={() => setDraggedHistoryId("")}
      data-list-density={listSettings.density} data-list-chrome={appearance.chrome} data-list-layout={appearance.layout} data-list-time={appearance.showTime}
      data-list-process={appearance.showProcess}
      data-keyboard-hint-style={rowHintPreview ? "rows" : undefined}
      style={{ "--list-preview-image-height": `${listSettings.imageHeight}px`, "--list-preview-font-size": `${listSettings.fontSize}px` } as CSSProperties}>
      {previewHidden && <div className="keyboard-preview-reopen"><span>剪贴板已隐藏，数字键恢复正常输入</span>
        <button type="button" onClick={() => { setPreviewHidden(false); stageRef.current?.focus(); }}>重新唤出</button></div>}
      <NextTitlebar view="clipboard" onView={onView} paused={paused} onPausedChange={onPausedChange}
        search={titlebarSearch ? { view: "clipboard", query, onQuery, filterActive } : undefined}
        keyboardHint={keyboardHint} previewChrome={previewChrome} updateNotice={props.updateNotice} />

      <div className="gpui-align-content next-content">
        <div ref={toolbarRef} className="next-toolbar">
          {!titlebarSearch && <StageSearch view="clipboard" query={query} onQuery={onQuery} filterActive={filterActive} />}
          <div className="next-categories" role="tablist" aria-label="剪贴板分类">
            {visible.map((item) => chip(item))}
          </div>
          <div className="next-more-anchor">
            <button type="button" className={`next-more${menuOpen ? " is-open" : ""}`} aria-haspopup="menu"
              aria-expanded={menuOpen} aria-label="更多分类与列表选项" title="更多分类与列表选项"
              onClick={() => setMenuOpen((open) => !open)}>
              <NextIcon name="more" />
            </button>
            {menuOpen && <div className="next-menu" role="menu">
              {props.phraseColumn && <button type="button" role="menuitem" onClick={() => {
                props.phraseColumn?.onChange(!split); setMenuOpen(false);
              }}><NextIcon name="panel-right" /><span>{split ? "隐藏收藏侧栏" : "显示收藏侧栏"}</span></button>}
              {overflow.map((item) => <button key={item.id} type="button" role="menuitemradio"
                aria-checked={category === item.id}
                onClick={() => { onCategory(item.id); setMenuOpen(false); }}>
                {item.process ? <span className="next-menu-process-dot" /> : <NextIcon name={item.icon} />}<span>{item.label}</span>
              </button>)}
              {overflow.length > 0 && <hr />}
              <button type="button" role="menuitem" onClick={() => setMenuOpen(false)}><NextIcon name="plus" /><span>添加进程筛选…</span></button>
              <button type="button" role="menuitem" onClick={() => setMenuOpen(false)}><NextIcon name="sliders" /><span>自定义分类…</span></button>
            </div>}
          </div>
          {/* Off-screen copy measures every chip at its current label state. */}
          <div ref={measureRef} className="next-categories next-categories--measure" aria-hidden>
            {categories.map((item) => chip(item, true))}
          </div>
        </div>

        <KeyboardPasteIndexContext.Provider value={rowHintPreview ? { active: keyboardActive, inactiveReason } : undefined}>
          <OverlayScrollArea onScrollToTop={props.onClearSelection}>{children}</OverlayScrollArea>
        </KeyboardPasteIndexContext.Provider>

        <footer className="next-footer">
          {titlebarSearch && <RecordingToggle paused={paused} onPausedChange={onPausedChange} />}
          <span className="next-footer-status" title={paused ? `已暂停记录 · ${count} 条` : `${count} 条`}>
            {paused ? <><b className="next-paused">已暂停记录</b> · {count} 条</> : `${count} 条`}
          </span>
          <span className="gpui-align-footer-spacer" />
          <button type="button" aria-label="添加" title="添加"><NextIcon name="plus" /></button>
          <button type="button" aria-label={editorOpen ? "关闭编辑" : "打开编辑"} title={editorOpen ? "关闭编辑" : "打开编辑"}
            aria-pressed={!!editorOpen} className={editorOpen ? "is-active" : undefined} onClick={onToggleEditor}><NextIcon name="panel-right" /></button>
          <button type="button" aria-label="超级菜单" title="超级菜单" onClick={onOpenSuperMenu}><NextIcon name="all" /></button>
          <button type="button" aria-label="设备互传" title="设备互传" aria-pressed={!!props.lanOpen} className={props.lanOpen ? "is-active" : undefined} onClick={onOpenLan}><NextIcon name="desktop" /></button>
          <GpuiListSettingsPopover value={listSettings} onChange={setListSettings} phraseColumn={props.phraseColumn} initiallyOpen={props.listSettingsInitiallyOpen} onMoreSettings={props.onOpenSettings} Icon={NextIcon} />
          {titlebarSearch && <button type="button" aria-label="设置" title="设置（含帮助与关于）" onClick={props.onOpenSettings}><NextIcon name="gear" /></button>}
        </footer>
      </div>
      {props.phraseColumn && <GpuiPhraseColumn visible={split} query={query}
        dragged={draggedHistoryId ? props.historyItems?.find((item) => item.id === draggedHistoryId) : undefined}
        onDropComplete={() => setDraggedHistoryId("")} />}
    </section>
  );
}

type NextVariables = CSSProperties & Record<`--gpui-${string}`, string>;

/** Layout and theme keys already arrive as `--gpui-*`; this adds the scrollbar section. */
export function nextStageStyle(): NextVariables {
  const style: NextVariables = {};
  for (const [key, value] of Object.entries(scrollbar)) {
    style[`--gpui-scrollbar-${key}`] = key.endsWith("Alpha") ? `${Math.round(value * 100)}%`
      : key.endsWith("Ms") ? `${value}ms` : `${value}px`;
  }
  for (const [key, value] of Object.entries(tokens.titlebarSearch)) {
    style[`--gpui-titlebar-search-${key}`] = `${value}px`;
  }
  for (const [key, value] of Object.entries(tokens.keyboardPasteIndex)) {
    style[`--gpui-keyboard-index-${key}`] = key.endsWith("Alpha") || key.endsWith("Mix")
      ? `${value * 100}%` : `${value}px`;
  }
  for (const [key, value] of Object.entries(tokens.listSettingsPopover)) {
    style[`--gpui-list-settings-${key}`] = `${value}px`;
  }
  return style;
}

const SCROLLBAR_IDLE_MS = scrollbar.idleHideMs;
const SCROLLBAR_MIN_THUMB = scrollbar.minThumb;

/**
 * Overlay scrollbar: no reserved gutter, a thin pill that appears while
 * scrolling or when the pointer reaches the edge strip, widens there and fades
 * out after a short idle period. The list itself keeps native smooth wheel.
 */
export function OverlayScrollArea({ children, onScrollToTop }: { children: ReactNode; onScrollToTop?: () => void }): JSX.Element {
  const wrapRef = useRef<HTMLDivElement>(null);
  const [thumb, setThumb] = useState<{ top: number; height: number } | null>(null);
  const [active, setActive] = useState(false);
  const [near, setNear] = useState(false);
  const [dragging, setDragging] = useState(false);
  const [showScrollToTop, setShowScrollToTop] = useState(false);
  const idleTimer = useRef<number>();

  const scroller = () => wrapRef.current?.querySelector<HTMLElement>(".gpui-align-list") ?? null;

  const measure = () => {
    const el = scroller();
    if (!el) return;
    const { scrollHeight, clientHeight, scrollTop } = el;
    setShowScrollToTop(scrollTop > 4);
    if (scrollHeight <= clientHeight + 1) { setThumb(null); return; }
    const track = clientHeight - 4;
    const height = Math.max(SCROLLBAR_MIN_THUMB, track * clientHeight / scrollHeight);
    const top = 2 + (track - height) * scrollTop / (scrollHeight - clientHeight);
    // Keep the same object when nothing moved, or the effect below re-renders forever.
    setThumb((current) => current && Math.abs(current.top - top) < 0.5 && Math.abs(current.height - height) < 0.5
      ? current : { top, height });
  };

  const wake = () => {
    setActive(true);
    window.clearTimeout(idleTimer.current);
    idleTimer.current = window.setTimeout(() => setActive(false), SCROLLBAR_IDLE_MS);
  };

  useEffect(() => {
    const el = scroller();
    if (!el) return;
    measure();
    const onScroll = () => { measure(); wake(); };
    el.addEventListener("scroll", onScroll, { passive: true });
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => { el.removeEventListener("scroll", onScroll); observer.disconnect(); window.clearTimeout(idleTimer.current); };
  });

  const startDrag = (event: React.PointerEvent<HTMLDivElement>) => {
    const el = scroller();
    if (!el || !thumb) return;
    event.preventDefault();
    const target = event.currentTarget;
    target.setPointerCapture(event.pointerId);
    setDragging(true);
    const startY = event.clientY;
    const startTop = el.scrollTop;
    const ratio = (el.scrollHeight - el.clientHeight) / (el.clientHeight - 4 - thumb.height);
    const move = (moveEvent: PointerEvent) => { el.scrollTop = startTop + (moveEvent.clientY - startY) * ratio; };
    const end = () => {
      setDragging(false);
      wake();
      target.removeEventListener("pointermove", move);
      target.removeEventListener("pointerup", end);
      target.removeEventListener("pointercancel", end);
    };
    target.addEventListener("pointermove", move);
    target.addEventListener("pointerup", end);
    target.addEventListener("pointercancel", end);
  };

  const visible = active || near || dragging;
  return (
    <div ref={wrapRef} className="next-scroll-area"
      onPointerMove={(event) => {
        const rect = event.currentTarget.getBoundingClientRect();
        // Only the edge strip reveals the bar; moving over rows does not (2026-10-14 feedback).
        setNear(rect.right - event.clientX <= scrollbar.hitWidth);
      }}
      onPointerLeave={() => setNear(false)}>
      {children}
      {onScrollToTop && showScrollToTop && <button type="button" className="next-scroll-to-top"
        aria-label="回到顶部" title="回到顶部" onClick={() => {
          onScrollToTop();
          scroller()?.scrollTo({ top: 0, behavior: window.matchMedia("(prefers-reduced-motion: reduce)").matches ? "instant" : "smooth" });
        }}><NextIcon name="arrow-up" size={16} /></button>}
      {thumb && <div className={["next-scrollbar", visible ? "is-visible" : "", near || dragging ? "is-expanded" : "", dragging ? "is-dragging" : ""].filter(Boolean).join(" ")}
        aria-hidden>
        <div className="next-scrollbar-thumb" style={{ top: thumb.top, height: thumb.height }} onPointerDown={startDrag} />
      </div>}
    </div>
  );
}
