import { useEffect, useId, useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import { createPortal } from "react-dom";
import { useSearchParams } from "react-router-dom";
import tokens from "../../../ui-design/clip-main.tokens.json";
import { CLIP_LIST_APPEARANCE_SIMPLE, CLIP_LIST_APPEARANCE_STANDARD, CLIP_LIST_HOVER_ACTION_OPTIONS, type ClipListAppearance, type ClipListAppearanceSlot } from "../core/clipListAppearanceConfig";
import { GpuiSettingsSegments } from "./GpuiSettingsSegments";
import { hideModeChoices, pasteModeChoices } from "./gpuiSettingsChoices";
import type { NextIcon as NextIconComponent } from "./GpuiAlignmentNextStage";
import "./GpuiListSettingsPopover.css";
import { favoriteFolders, useFavoritePreview } from "./gpuiFavoritePreview";

function PhraseFolderSetting({ english }: { english: boolean }) {
  const { items, sourceId, setSourceId } = useFavoritePreview();
  return <label className="lsp-row lsp-phrase-source"><span>{english ? "Source folder" : "分类来源收藏夹"}</span>
    <select value={sourceId} onChange={(event) => setSourceId(event.target.value)}>
      {favoriteFolders(items).map(({ id, path }) => <option key={id} value={id}>{path}</option>)}
    </select></label>;
}

export type ListSettingsPreview = {
  density: "compact" | "relaxed";
  slot: ClipListAppearanceSlot;
  custom: ClipListAppearance;
  separatePinned: boolean;
  hoverPreview: boolean;
  imageHeight: number;
  noFocus: boolean;
  dismiss: string;
  execute: number;
  idleReturnToTop: boolean;
  idleReturnSeconds: number;
};

export function initialListSettingsPreview(): ListSettingsPreview {
  return { density: "compact", slot: "standard", custom: { ...CLIP_LIST_APPEARANCE_SIMPLE },
    separatePinned: true, hoverPreview: true, imageHeight: 160, noFocus: true, dismiss: "edgeHide", execute: 1,
    idleReturnToTop: true, idleReturnSeconds: 60 };
}

function Segment<T extends string>({ label, value, options, onChange }: {
  label: string; value: T; options: readonly (readonly [T, string])[]; onChange: (value: T) => void;
}): JSX.Element {
  return <div className="lsp-segment" role="group" aria-label={label}>
    {options.map(([key, text]) => <button type="button" key={key} aria-pressed={key === value}
      onClick={() => onChange(key)}>{text}</button>)}
  </div>;
}

function Toggle({ label, value, help, onChange }: {
  label: string; value: boolean; help?: string; onChange: (value: boolean) => void;
}): JSX.Element {
  return <label className="lsp-row lsp-toggle-row"><span>{label}{help && <span className="lsp-help" tabIndex={0} aria-label={help} title={help}>?</span>}</span>
    <input type="checkbox" role="switch" checked={value} onChange={(event) => onChange(event.target.checked)} />
    <span className="lsp-switch" aria-hidden="true" />
  </label>;
}

export function GpuiListSettingsPopover({ value, onChange, initiallyOpen = false, onMoreSettings, phraseColumn, Icon: NextIcon }: {
  value: ListSettingsPreview; onChange: (value: ListSettingsPreview) => void;
  initiallyOpen?: boolean; onMoreSettings?: () => void;
  phraseColumn?: { visible: boolean; onChange: (visible: boolean) => void };
  Icon: typeof NextIconComponent;
}): JSX.Element {
  const [open, setOpen] = useState(initiallyOpen);
  const [searchParams] = useSearchParams();
  const english = searchParams.get("lang") === "en";
  const text = (zh: string, en: string) => english ? en : zh;
  const [page, setPage] = useState<"appearance" | "behavior">("appearance");
  const [categoryDemo, setCategoryDemo] = useState(false);
  const [position, setPosition] = useState<CSSProperties>({});
  const [portalRoot, setPortalRoot] = useState<HTMLElement | null>(null);
  const [heightDraft, setHeightDraft] = useState(String(value.imageHeight));
  const [idleSecondsDraft, setIdleSecondsDraft] = useState(String(value.idleReturnSeconds));
  const triggerRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const id = useId();
  const update = (patch: Partial<ListSettingsPreview>) => onChange({ ...value, ...patch });
  const custom = (patch: Partial<ClipListAppearance>) => update({ custom: { ...value.custom, ...patch } });
  const close = (restoreFocus = false) => { setOpen(false); if (restoreFocus) triggerRef.current?.focus({ preventScroll: true }); };
  const dismissOptions = hideModeChoices(english);
  const executeOptions = pasteModeChoices(english);
  useEffect(() => setHeightDraft(String(value.imageHeight)), [value.imageHeight]);
  useEffect(() => setIdleSecondsDraft(String(value.idleReturnSeconds)), [value.idleReturnSeconds]);
  const commitHeight = () => {
    const parsed = Number(heightDraft);
    const next = heightDraft.trim() && Number.isFinite(parsed) ? Math.max(40, Math.min(640, Math.round(parsed))) : value.imageHeight;
    setHeightDraft(String(next)); update({ imageHeight: next });
  };
  const commitIdleSeconds = () => {
    const parsed = Number(idleSecondsDraft);
    const next = idleSecondsDraft.trim() && Number.isFinite(parsed)
      ? Math.max(1, Math.min(86400, Math.round(parsed))) : value.idleReturnSeconds;
    setIdleSecondsDraft(String(next)); update({ idleReturnSeconds: next });
  };

  useLayoutEffect(() => {
    if (!open) return;
    const trigger = triggerRef.current;
    const stage = trigger?.closest<HTMLElement>(".next-stage");
    if (!trigger || !stage) return;
    setPortalRoot(stage);
    const measure = () => {
      const rect = stage.getBoundingClientRect();
      const anchor = trigger.getBoundingClientRect();
      const p = tokens.listSettingsPopover;
      setPosition({ bottom: rect.bottom - anchor.top + p.anchorGap, maxHeight: Math.max(100, anchor.top - rect.top - p.inset - p.anchorGap),
        "--lsp-arrow-right": `${Math.max(16, rect.right - (anchor.left + anchor.width / 2) - p.inset - 4)}px` } as CSSProperties);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(stage);
    observer.observe(trigger);
    return () => observer.disconnect();
  }, [open]);

  useEffect(() => {
    if (!open) return;
    panelRef.current?.focus({ preventScroll: true });
  }, [open, portalRoot]);

  useEffect(() => {
    if (!open) return;
    const isInside = (target: EventTarget | null) => target instanceof Node && (panelRef.current?.contains(target)
      || triggerRef.current?.contains(target) || (target instanceof Element
        && target.closest("[data-lsp-choice-owner]")?.getAttribute("data-lsp-choice-owner") === id));
    const outside = (event: PointerEvent) => {
      if (!isInside(event.target)) close();
    };
    const keydown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault(); event.stopPropagation();
        close(true);
      }
      if (event.key === "Tab" && !isInside(event.target)) close();
    };
    document.addEventListener("pointerdown", outside);
    document.addEventListener("keydown", keydown, true);
    return () => { document.removeEventListener("pointerdown", outside); document.removeEventListener("keydown", keydown, true); };
  }, [open, portalRoot, id]);

  return <>
    <button ref={triggerRef} type="button" className={`list-settings-trigger${open ? " is-active" : ""}`}
      aria-label={text("列表显示设置", "List style")} title={open ? undefined : text("列表显示设置", "List style")} aria-expanded={open} aria-haspopup="dialog" aria-controls={open ? id : undefined}
      onClick={() => { setOpen((current) => !current); }}><NextIcon name="sliders" /></button>
    {open && portalRoot && createPortal(<div ref={panelRef} id={id} className="list-settings-popover" role="dialog" aria-label={text("列表设置", "List settings")} tabIndex={-1} style={position}>
      <div className="lsp-topbar">
      <div className="lsp-tabs" role="tablist" aria-label={text("列表设置分类", "List settings category")}>
        {([["appearance", text("列表外观", "Style")], ["behavior", text("交互行为", "Behavior")]] as const).map(([key, label]) =>
          <button key={key} type="button" role="tab" id={`${id}-${key}`} aria-controls={`${id}-content`} aria-selected={page === key}
            tabIndex={page === key ? 0 : -1} onClick={() => { setPage(key); }}
            onKeyDown={(event) => {
              if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
              event.preventDefault(); const next = page === "appearance" ? "behavior" : "appearance";
              setPage(next); document.getElementById(`${id}-${next}`)?.focus();
            }}>{label}</button>)}
      </div>
      <button type="button" className="lsp-close" aria-label={text("关闭列表设置", "Close list settings")} title={text("关闭", "Close")} onClick={() => close(true)}><NextIcon name="close" /></button>
      </div>
      <div className="lsp-body" id={`${id}-content`} role="tabpanel" aria-labelledby={`${id}-${page}`} key={page}>
        {page === "appearance" ? <>
          {phraseColumn && <Toggle label={text("双列显示收藏", "Favorites sidebar")}
            value={phraseColumn.visible} onChange={phraseColumn.onChange} />}
          {phraseColumn?.visible && <PhraseFolderSetting english={english} />}
          <div className="lsp-style-section">
            <div className="lsp-presets" role="group" aria-label="外观配置">
              {([["standard", "标准", "圆角卡片"], ["simple", "简约", "横线分隔"], ["custom", "我的", "自定义外观"]] as const).map(([key, label, help]) =>
                <button type="button" key={key} className={`lsp-preset lsp-preset--${key}`} aria-pressed={value.slot === key} title={help} onClick={() => update({ slot: key })}>
                  <span className="lsp-mini-list" aria-hidden="true">{key === "custom" ? <NextIcon name="sliders" size={20} /> : <><i /><i /></>}</span>
                  <span>{label}</span>{value.slot === key && <span className="lsp-check" aria-hidden="true">✓</span>}
                </button>)}
            </div>
          </div>
          <div className="lsp-row"><span>列表密度</span><Segment label="列表密度" value={value.density} options={[["compact", "紧凑"], ["relaxed", "宽松"]]} onChange={(density) => update({ density })} /></div>
          {value.slot === "custom" && <details className="lsp-custom" open>
            <summary>自定义外观</summary>
            <div className="lsp-copy-presets"><button type="button" onClick={() => update({ custom: { ...CLIP_LIST_APPEARANCE_STANDARD } })}>从标准复制</button><button type="button" onClick={() => update({ custom: { ...CLIP_LIST_APPEARANCE_SIMPLE } })}>从简约复制</button></div>
            <div className="lsp-row"><span>条目外壳</span><Segment label="条目外壳" value={value.custom.chrome} options={[["rounded", "圆角"], ["hairline", "横线"], ["flush", "无框"]]} onChange={(chrome) => custom({ chrome })} /></div>
            <div className="lsp-row"><span>行布局</span><Segment label="行布局" value={value.custom.layout} options={[["standard", "标准"], ["minimal", "简洁"]]} onChange={(layout) => custom({ layout })} /></div>
            <Toggle label="显示来源进程" value={value.custom.showProcess} onChange={(showProcess) => custom({ showProcess })} />
            <Toggle label="显示时间" value={value.custom.showTime} onChange={(showTime) => custom({ showTime })} />
            <div className="lsp-caption">悬停按键</div><div className="lsp-action-options">{CLIP_LIST_HOVER_ACTION_OPTIONS.map(({ key, label }) =>
              <label key={key}><input type="checkbox" checked={value.custom.hoverActions.includes(key)} onChange={(event) => custom({ hoverActions: event.target.checked ? [...value.custom.hoverActions, key] : value.custom.hoverActions.filter((action) => action !== key) })} />{label}</label>)}</div>
          </details>}
          <div className="lsp-divider" />
          <Toggle label="置顶项单独分栏" value={value.separatePinned} help="将置顶条目单独显示在一个分栏中。" onChange={(separatePinned) => update({ separatePinned })} />
          <Toggle label="图片与视频悬停预览" value={value.hoverPreview} onChange={(hoverPreview) => update({ hoverPreview })} />
          <div className="lsp-row"><label htmlFor={`${id}-height`}>图片预览高度<span className="lsp-help" tabIndex={0} title="列表内图片的最大显示高度，范围 40–640 px。">?</span></label>
            <div className="lsp-stepper"><button type="button" aria-label="减小图片预览高度" disabled={value.imageHeight <= 40} onClick={() => update({ imageHeight: Math.max(40, value.imageHeight - 10) })}>−</button>
              <input id={`${id}-height`} type="number" min={40} max={640} step={10} value={heightDraft}
                onChange={(event) => setHeightDraft(event.target.value)} onBlur={commitHeight}
                onKeyDown={(event) => { if (event.key === "Enter") { commitHeight(); event.currentTarget.blur(); } }} />
              <span>px</span><button type="button" aria-label="增大图片预览高度" disabled={value.imageHeight >= 640} onClick={() => update({ imageHeight: Math.min(640, value.imageHeight + 10) })}>+</button></div>
          </div>
          <button type="button" className="lsp-category-link" onClick={() => setCategoryDemo((current) => !current)}>自定义分类标签<NextIcon name="chevron-right" size={14} /></button>
          {categoryDemo && <div className="lsp-demo-note" role="status">分类标签编辑沿用现有入口，此处仅预览列表设置。</div>}
        </> : <>
          <div className="lsp-caption">{text("窗口", "Window")}</div>
          <Toggle label={text("无焦点模式", "Keep app focus")} value={value.noFocus}
            help={text("开启后，剪贴板窗口不抢走当前应用焦点；关闭后打开窗口会聚焦搜索框。", "Allow typing without taking focus. When off, opening the window activates it and focuses search.")}
            onChange={(noFocus) => update({ noFocus })} />
          <div className="lsp-field"><span>{text("隐藏方式", "Hide mode")}</span>
            <GpuiSettingsSegments label={text("隐藏方式", "Hide mode")} value={value.dismiss}
              options={dismissOptions} onChange={(dismiss) => update({ dismiss })} /></div>
          <div className="lsp-divider" /><div className="lsp-caption">{text("列表操作", "List actions")}</div>
          <div className="lsp-field"><span>{text("粘贴方式", "Paste on")}</span>
            <GpuiSettingsSegments label={text("粘贴方式", "Paste on")} value={value.execute}
              options={executeOptions} onChange={(execute) => update({ execute })} /></div>
          <Toggle label={text("自动回到顶部", "Auto-return to top")} value={value.idleReturnToTop}
            help={text("隐藏满 0.5 秒后回顶并清除选中，快速重开保留位置；使用、编辑或弹层打开时暂缓，保留搜索与筛选。", "Return to the top and clear selection after hiding for 0.5 seconds; a quick reopen keeps the position. Defer while in use, editing or a popup is open; keep search and filters.")}
            onChange={(idleReturnToTop) => update({ idleReturnToTop })} />
          <div className="lsp-row"><label htmlFor={`${id}-idle-seconds`}>{text("闲置时间（秒）", "Idle time (s)")}<span className="lsp-help" tabIndex={0} title={text("范围 1–86400 秒，仅在开启自动回到顶部时生效。", "Applies when automatic return to top is enabled. Range: 1–86400 seconds.")}>?</span></label>
            <div className="lsp-stepper lsp-stepper--seconds"><button type="button" aria-label={text("减少闲置时间", "Decrease idle time")} disabled={!value.idleReturnToTop || value.idleReturnSeconds <= 1} onClick={() => update({ idleReturnSeconds: Math.max(1, value.idleReturnSeconds - 1) })}>−</button>
              <input id={`${id}-idle-seconds`} type="number" min={1} max={86400} step={1} disabled={!value.idleReturnToTop} value={idleSecondsDraft}
                onChange={(event) => setIdleSecondsDraft(event.target.value)} onBlur={commitIdleSeconds}
                onKeyDown={(event) => { if (event.key === "Enter") { commitIdleSeconds(); event.currentTarget.blur(); } }} />
              <button type="button" aria-label={text("增加闲置时间", "Increase idle time")} disabled={!value.idleReturnToTop || value.idleReturnSeconds >= 86400} onClick={() => update({ idleReturnSeconds: Math.min(86400, value.idleReturnSeconds + 1) })}>+</button></div>
          </div>
        </>}
      </div>
      <footer className="lsp-footer"><button type="button" className="lsp-more" onClick={() => { close(); onMoreSettings?.(); }}>{text("更多设置", "More settings")}<NextIcon name="chevron-right" size={13} /></button><button type="button" className="lsp-done" onClick={() => close(true)}>{text("完成", "Done")}</button></footer>
    </div>, portalRoot)}
  </>;
}
