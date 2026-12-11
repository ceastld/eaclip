import { createPortal } from "react-dom";
import type { ClipListExecuteMode } from "../core/clipHostExecutionContext";
import { normalizeClipListExecuteMode } from "../core/clipHostExecutionContext";
import { CLIP_LIST_EXECUTE_MODE_OPTIONS } from "../core/clipListExecuteModeOptions";
import {
  CLIP_LIST_IMAGE_PREVIEW_MAX_HEIGHT_MAX_PX,
  CLIP_LIST_IMAGE_PREVIEW_MAX_HEIGHT_MIN_PX,
  type ClipListLayoutDensity
} from "../core/clipListLayoutConfig";
import {
  CLIP_LIST_APPEARANCE_SIMPLE,
  CLIP_LIST_APPEARANCE_STANDARD,
  CLIP_LIST_HOVER_ACTION_OPTIONS,
  type ClipListAppearance,
  type ClipListAppearanceSlot,
  type ClipListHoverActionKey,
  type ClipListItemChrome,
  type ClipListRowLayout
} from "../core/clipListAppearanceConfig";
import { buildMainHostSettingsConfigRoute } from "../core/mainHostTitleBar";
import { requestMainHostOpenRoute } from "../core/mainHostChrome";
import {
  CLIP_HOST_DISMISS_BEHAVIOR_OPTIONS,
  type ClipHostDismissBehavior
} from "../core/clipHostDismissBehavior";
import { ClipToolbarDropdown } from "./ClipToolbarDropdown";

export type ClipListSettingsPanelProps = {
  clipListLayoutDensity: ClipListLayoutDensity;
  appearanceSlot: ClipListAppearanceSlot;
  customAppearance: ClipListAppearance;
  clipListImagePreviewMaxHeightPx: number;
  clipListExecuteMode: ClipListExecuteMode;
  enableNoFocusMode: boolean;
  dismissBehavior: ClipHostDismissBehavior;
  showClipboardOnlyOptions?: boolean;
  separatePinnedUi?: boolean;
  clipListImageHoverPreviewEnabled?: boolean;
  onLayoutDensityChange: (next: ClipListLayoutDensity) => void;
  onAppearanceSlotChange: (next: ClipListAppearanceSlot) => void;
  onCustomAppearanceChange: (partial: Partial<ClipListAppearance>) => void;
  onCopyPresetToCustom: (source: ClipListAppearance) => void;
  onImagePreviewMaxHeightChange: (next: number) => void;
  onExecuteModeChange: (next: ClipListExecuteMode) => void;
  onEnableNoFocusModeChange: (next: boolean) => void;
  onDismissBehaviorChange: (next: ClipHostDismissBehavior) => void;
  onSeparatePinnedUiChange?: (next: boolean) => void;
  onImageHoverPreviewChange?: (next: boolean) => void;
  onClose: () => void;
  onCustomizeCategoryTabs?: () => void;
  moreSettingsConfigId?: string;
};

export function ClipListSettingsPanel(props: ClipListSettingsPanelProps): JSX.Element {
  const {
    clipListLayoutDensity,
    appearanceSlot,
    customAppearance,
    clipListImagePreviewMaxHeightPx,
    clipListExecuteMode,
    enableNoFocusMode,
    dismissBehavior,
    showClipboardOnlyOptions = false,
    separatePinnedUi = false,
    clipListImageHoverPreviewEnabled = false,
    onLayoutDensityChange,
    onAppearanceSlotChange,
    onCustomAppearanceChange,
    onCopyPresetToCustom,
    onImagePreviewMaxHeightChange,
    onExecuteModeChange,
    onEnableNoFocusModeChange,
    onDismissBehaviorChange,
    onSeparatePinnedUiChange,
    onImageHoverPreviewChange,
    onClose,
    onCustomizeCategoryTabs,
    moreSettingsConfigId = "clip"
  } = props;

  const editingCustom = appearanceSlot === "custom";

  const toggleHover = (key: ClipListHoverActionKey, on: boolean): void => {
    const next = on
      ? CLIP_LIST_HOVER_ACTION_OPTIONS.map((item) => item.key).filter(
          (item) => item === key || customAppearance.hoverActions.includes(item)
        )
      : customAppearance.hoverActions.filter((item) => item !== key);
    onCustomAppearanceChange({ hoverActions: next });
  };

  return createPortal(
    <div
      id="clip-bottom-toolbar-settings-panel"
      className="app-bottom-toolbar-settings-panel"
      role="dialog"
      aria-label="列表常用设置"
      aria-modal="true"
    >
      <div className="clip-filter-section">
        <div className="clip-filter-title">列表显示</div>
        <div className="clip-layout-density-segment" role="radiogroup" aria-label="列表布局">
          <label className="clip-layout-density-segment__option">
            <input
              type="radio"
              name="clip-list-layout-density"
              value="compact"
              checked={clipListLayoutDensity === "compact"}
              onChange={() => onLayoutDensityChange("compact")}
            />
            <span className="clip-layout-density-segment__label">紧凑</span>
          </label>
          <label className="clip-layout-density-segment__option">
            <input
              type="radio"
              name="clip-list-layout-density"
              value="relaxed"
              checked={clipListLayoutDensity === "relaxed"}
              onChange={() => onLayoutDensityChange("relaxed")}
            />
            <span className="clip-layout-density-segment__label">宽松</span>
          </label>
        </div>
        <div className="clip-filter-title">外观配置</div>
        <div
          className="clip-layout-density-segment clip-list-display-segment"
          role="radiogroup"
          aria-label="列表外观配置"
        >
          <label className="clip-layout-density-segment__option" title="圆角卡片，完整悬停按键">
            <input
              type="radio"
              name="clip-list-appearance-slot"
              value="standard"
              checked={appearanceSlot === "standard"}
              onChange={() => onAppearanceSlotChange("standard")}
            />
            <span className="clip-layout-density-segment__label">标准</span>
          </label>
          <label className="clip-layout-density-segment__option" title="横线分隔，较少悬停按键">
            <input
              type="radio"
              name="clip-list-appearance-slot"
              value="simple"
              checked={appearanceSlot === "simple"}
              onChange={() => onAppearanceSlotChange("simple")}
            />
            <span className="clip-layout-density-segment__label">简约</span>
          </label>
          <label className="clip-layout-density-segment__option" title="自定义外壳、进程与悬停按键">
            <input
              type="radio"
              name="clip-list-appearance-slot"
              value="custom"
              checked={appearanceSlot === "custom"}
              onChange={() => onAppearanceSlotChange("custom")}
            />
            <span className="clip-layout-density-segment__label">我的</span>
          </label>
        </div>
        {editingCustom ? (
          <div className="clip-list-custom-appearance">
            <div className="clip-list-custom-appearance__copies">
              <button type="button" onClick={() => onCopyPresetToCustom(CLIP_LIST_APPEARANCE_STANDARD)}>
                从标准复制
              </button>
              <button type="button" onClick={() => onCopyPresetToCustom(CLIP_LIST_APPEARANCE_SIMPLE)}>
                从简约复制
              </button>
            </div>
            <div className="clip-filter-title">外壳</div>
            <div className="clip-layout-density-segment" role="radiogroup" aria-label="条目外壳">
              {(
                [
                  ["rounded", "圆角"],
                  ["hairline", "横线"],
                  ["flush", "无框"]
                ] as const
              ).map(([value, label]) => (
                <label key={value} className="clip-layout-density-segment__option">
                  <input
                    type="radio"
                    name="clip-list-custom-chrome"
                    value={value}
                    checked={customAppearance.chrome === value}
                    onChange={() => onCustomAppearanceChange({ chrome: value as ClipListItemChrome })}
                  />
                  <span className="clip-layout-density-segment__label">{label}</span>
                </label>
              ))}
            </div>
            <div className="clip-filter-title">行布局</div>
            <div className="clip-layout-density-segment" role="radiogroup" aria-label="行布局">
              <label className="clip-layout-density-segment__option">
                <input
                  type="radio"
                  name="clip-list-custom-layout"
                  value="standard"
                  checked={customAppearance.layout === "standard"}
                  onChange={() => onCustomAppearanceChange({ layout: "standard" as ClipListRowLayout })}
                />
                <span className="clip-layout-density-segment__label">标准行</span>
              </label>
              <label className="clip-layout-density-segment__option">
                <input
                  type="radio"
                  name="clip-list-custom-layout"
                  value="minimal"
                  checked={customAppearance.layout === "minimal"}
                  onChange={() => onCustomAppearanceChange({ layout: "minimal" as ClipListRowLayout })}
                />
                <span className="clip-layout-density-segment__label">简洁行</span>
              </label>
            </div>
            <label className="app-bottom-toolbar-separate-pinned app-bottom-toolbar-separate-pinned--panel">
              <input
                type="checkbox"
                checked={customAppearance.showProcess}
                onChange={(e) => onCustomAppearanceChange({ showProcess: e.target.checked })}
              />
              <span>显示来源进程</span>
            </label>
            <label className="app-bottom-toolbar-separate-pinned app-bottom-toolbar-separate-pinned--panel">
              <input
                type="checkbox"
                checked={customAppearance.showTime}
                onChange={(e) => onCustomAppearanceChange({ showTime: e.target.checked })}
              />
              <span>显示时间</span>
            </label>
            <div className="clip-filter-title">悬停按键</div>
            {CLIP_LIST_HOVER_ACTION_OPTIONS.map((item) => (
              <label
                key={item.key}
                className="app-bottom-toolbar-separate-pinned app-bottom-toolbar-separate-pinned--panel"
              >
                <input
                  type="checkbox"
                  checked={customAppearance.hoverActions.includes(item.key)}
                  onChange={(e) => toggleHover(item.key, e.target.checked)}
                />
                <span>{item.label}</span>
              </label>
            ))}
          </div>
        ) : null}
        {showClipboardOnlyOptions ? (
          <>
            <label className="app-bottom-toolbar-separate-pinned app-bottom-toolbar-separate-pinned--panel">
              <input
                type="checkbox"
                checked={separatePinnedUi}
                onChange={(e) => onSeparatePinnedUiChange?.(e.target.checked)}
              />
              <span>单独显示置顶项</span>
            </label>
            <label
              className="app-bottom-toolbar-separate-pinned app-bottom-toolbar-separate-pinned--panel"
              title="仅剪贴板页列表中的图片：悬停缩略图时是否显示预览浮层。"
            >
              <input
                type="checkbox"
                checked={clipListImageHoverPreviewEnabled}
                onChange={(e) => onImageHoverPreviewChange?.(e.target.checked)}
              />
              <span>列表图片悬停预览</span>
            </label>
          </>
        ) : null}
        {showClipboardOnlyOptions && onCustomizeCategoryTabs ? (
          <button
            type="button"
            className="clip-list-settings-customize-tabs"
            onClick={() => {
              onCustomizeCategoryTabs();
            }}
          >
            自定义分类标签
          </button>
        ) : null}
        <label
          className="app-bottom-toolbar-separate-pinned app-bottom-toolbar-separate-pinned--panel clip-list-image-max-height-setting"
          title="历史列表中图片缩略图的最大显示高度。"
        >
          <span className="clip-list-image-max-height-setting__label">列表图片最大高度</span>
          <input
            type="range"
            className="clip-list-image-max-height-setting__range"
            min={CLIP_LIST_IMAGE_PREVIEW_MAX_HEIGHT_MIN_PX}
            max={CLIP_LIST_IMAGE_PREVIEW_MAX_HEIGHT_MAX_PX}
            step={10}
            value={clipListImagePreviewMaxHeightPx}
            onChange={(e) => onImagePreviewMaxHeightChange(Number(e.target.value))}
          />
          <span className="clip-list-image-max-height-setting__value">{clipListImagePreviewMaxHeightPx}px</span>
        </label>
        <label
          className="app-bottom-toolbar-separate-pinned app-bottom-toolbar-separate-pinned--panel"
          title="开启时剪贴板窗口不抢焦点即可输入；关闭后打开窗口会激活并聚焦搜索框。"
        >
          <input
            type="checkbox"
            checked={enableNoFocusMode}
            onChange={(e) => onEnableNoFocusModeChange(e.target.checked)}
          />
          <span>无焦点模式</span>
        </label>
        <div className="clip-filter-title">窗口失焦行为</div>
        <div
          className="clip-layout-density-segment clip-host-dismiss-behavior-segment"
          role="radiogroup"
          aria-label="窗口失焦行为"
        >
          {CLIP_HOST_DISMISS_BEHAVIOR_OPTIONS.map((option) => (
            <label
              key={option.value}
              className="clip-layout-density-segment__option"
              title={option.title}
            >
              <input
                type="radio"
                name="clip-host-dismiss-behavior"
                value={option.value}
                checked={dismissBehavior === option.value}
                onChange={() => onDismissBehaviorChange(option.value)}
              />
              <span className="clip-layout-density-segment__label">{option.label}</span>
            </label>
          ))}
        </div>
      </div>
      <div className="clip-filter-section">
        <div className="clip-filter-title" id="clip-list-execute-mode-label">
          列表项粘贴触发方式
        </div>
        <div className="app-bottom-toolbar-execute app-bottom-toolbar-execute--panel">
          <ClipToolbarDropdown
            id="clip-list-execute-mode"
            value={clipListExecuteMode}
            options={CLIP_LIST_EXECUTE_MODE_OPTIONS}
            onChange={(next) => onExecuteModeChange(normalizeClipListExecuteMode(next))}
            ariaLabelledBy="clip-list-execute-mode-label"
            stretch
          />
        </div>
      </div>
      <div className="clip-filter-actions">
        <button
          type="button"
          onClick={() => {
            onClose();
            requestMainHostOpenRoute(buildMainHostSettingsConfigRoute(moreSettingsConfigId));
          }}
        >
          更多
        </button>
        <button type="button" onClick={onClose}>
          完成
        </button>
      </div>
    </div>,
    document.body
  );
}
