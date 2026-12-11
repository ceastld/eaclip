import type { RefObject } from "react";
import type { ClipListExecuteMode } from "../core/clipHostExecutionContext";
import type { ClipListLayoutDensity } from "../core/clipListLayoutConfig";
import type {
  ClipListAppearance,
  ClipListAppearanceSlot
} from "../core/clipListAppearanceConfig";
import type { ClipHostDismissBehavior } from "../core/clipHostDismissBehavior";
import { ClipListItemFaIcon, faLightCog, faLightPlus, faLightThLarge, faLightTrashAlt } from "./clipListItemFaIcons";
import { ClipListSettingsPanel } from "./ClipListSettingsPanel";

export type ClipBottomToolbarVariant = "clipboard" | "favorites";

export type ClipBottomToolbarProps = {
  variant: ClipBottomToolbarVariant;
  total: number;
  loaded: number;
  settingsOpen: boolean;
  onSettingsOpenChange: (open: boolean) => void;
  settingsPopupRef: RefObject<HTMLDivElement>;
  clipListLayoutDensity: ClipListLayoutDensity;
  appearanceSlot: ClipListAppearanceSlot;
  customAppearance: ClipListAppearance;
  clipListImagePreviewMaxHeightPx: number;
  clipListExecuteMode: ClipListExecuteMode;
  enableNoFocusMode: boolean;
  dismissBehavior: ClipHostDismissBehavior;
  onLayoutDensityChange: (next: ClipListLayoutDensity) => void;
  onAppearanceSlotChange: (next: ClipListAppearanceSlot) => void;
  onCustomAppearanceChange: (partial: Partial<ClipListAppearance>) => void;
  onCopyPresetToCustom: (source: ClipListAppearance) => void;
  onImagePreviewMaxHeightChange: (next: number) => void;
  onExecuteModeChange: (next: ClipListExecuteMode) => void;
  onEnableNoFocusModeChange: (next: boolean) => void;
  onDismissBehaviorChange: (next: ClipHostDismissBehavior) => void;
  onClipboardAdd?: () => void;
  onClipboardClear?: () => void;
  showClipboardOnlySettings?: boolean;
  separatePinnedUi?: boolean;
  clipListImageHoverPreviewEnabled?: boolean;
  onSeparatePinnedUiChange?: (next: boolean) => void;
  onImageHoverPreviewChange?: (next: boolean) => void;
  onOpenSuperPanel?: () => void;
  onCustomizeCategoryTabs?: () => void;
  moreSettingsConfigId?: string;
};

export function ClipBottomToolbar(props: ClipBottomToolbarProps): JSX.Element {
  const {
    variant,
    total,
    loaded,
    settingsOpen,
    onSettingsOpenChange,
    settingsPopupRef,
    clipListLayoutDensity,
    appearanceSlot,
    customAppearance,
    clipListImagePreviewMaxHeightPx,
    clipListExecuteMode,
    enableNoFocusMode,
    dismissBehavior,
    onLayoutDensityChange,
    onAppearanceSlotChange,
    onCustomAppearanceChange,
    onCopyPresetToCustom,
    onImagePreviewMaxHeightChange,
    onExecuteModeChange,
    onEnableNoFocusModeChange,
    onDismissBehaviorChange,
    onClipboardAdd,
    onClipboardClear,
    showClipboardOnlySettings = false,
    separatePinnedUi,
    clipListImageHoverPreviewEnabled,
    onSeparatePinnedUiChange,
    onImageHoverPreviewChange,
    onOpenSuperPanel,
    onCustomizeCategoryTabs,
    moreSettingsConfigId
  } = props;

  const ariaLabel = variant === "favorites" ? "收藏列表底部操作" : "列表底部操作";

  return (
    <div className="toolbar app-bottom-toolbar" role="toolbar" aria-label={ariaLabel}>
      <div
        className="app-bottom-toolbar-list-stats"
        role="status"
        aria-live="polite"
        title={`已加载 ${loaded} / 总数 ${total}`}
      >
        {loaded < total ? `${loaded} / ${total} 条` : `${total} 条`}
      </div>
      {variant === "clipboard" ? (
        <div className="app-bottom-toolbar-actions app-bottom-toolbar-actions--leading">
          <button
            type="button"
            className="app-bottom-toolbar-icon-button"
            aria-label="添加"
            title="添加"
            onClick={onClipboardAdd}
          >
            <ClipListItemFaIcon glyph={faLightPlus} className="app-bottom-toolbar-icon" />
          </button>
          <button
            type="button"
            className="app-bottom-toolbar-icon-button app-bottom-toolbar-icon-button--danger"
            aria-label="清空"
            title="清空"
            onClick={onClipboardClear}
          >
            <ClipListItemFaIcon glyph={faLightTrashAlt} className="app-bottom-toolbar-icon" />
          </button>
        </div>
      ) : null}
      <div className="app-bottom-toolbar-trailing">
        {variant === "favorites" && onOpenSuperPanel ? (
          <button
            type="button"
            className="app-bottom-toolbar-icon-button"
            aria-label="打开超级面板"
            title="打开超级面板"
            onClick={onOpenSuperPanel}
          >
            <ClipListItemFaIcon glyph={faLightThLarge} className="app-bottom-toolbar-icon" />
          </button>
        ) : null}
        <div className="filter-popup-anchor" ref={settingsPopupRef}>
          <button
            type="button"
            className="app-bottom-toolbar-settings-trigger app-bottom-toolbar-icon-button"
            aria-expanded={settingsOpen}
            aria-haspopup="dialog"
            aria-controls={settingsOpen ? "clip-bottom-toolbar-settings-panel" : undefined}
            aria-label="设置"
            title="设置"
            onClick={() => onSettingsOpenChange(!settingsOpen)}
          >
            <ClipListItemFaIcon glyph={faLightCog} className="app-bottom-toolbar-icon" />
          </button>
          {settingsOpen ? (
            <ClipListSettingsPanel
              clipListLayoutDensity={clipListLayoutDensity}
              appearanceSlot={appearanceSlot}
              customAppearance={customAppearance}
              clipListImagePreviewMaxHeightPx={clipListImagePreviewMaxHeightPx}
              clipListExecuteMode={clipListExecuteMode}
              enableNoFocusMode={enableNoFocusMode}
              dismissBehavior={dismissBehavior}
              showClipboardOnlyOptions={showClipboardOnlySettings}
              separatePinnedUi={separatePinnedUi}
              clipListImageHoverPreviewEnabled={clipListImageHoverPreviewEnabled}
              onLayoutDensityChange={(next) => void onLayoutDensityChange(next)}
              onAppearanceSlotChange={(next) => void onAppearanceSlotChange(next)}
              onCustomAppearanceChange={(partial) => void onCustomAppearanceChange(partial)}
              onCopyPresetToCustom={(source) => void onCopyPresetToCustom(source)}
              onImagePreviewMaxHeightChange={(next) => void onImagePreviewMaxHeightChange(next)}
              onExecuteModeChange={(next) => void onExecuteModeChange(next)}
              onEnableNoFocusModeChange={(next) => void onEnableNoFocusModeChange(next)}
              onDismissBehaviorChange={(next) => void onDismissBehaviorChange(next)}
              onSeparatePinnedUiChange={
                onSeparatePinnedUiChange
                  ? (next) => void onSeparatePinnedUiChange(next)
                  : undefined
              }
              onImageHoverPreviewChange={
                onImageHoverPreviewChange
                  ? (next) => void onImageHoverPreviewChange(next)
                  : undefined
              }
              onClose={() => onSettingsOpenChange(false)}
              onCustomizeCategoryTabs={onCustomizeCategoryTabs}
              moreSettingsConfigId={moreSettingsConfigId}
            />
          ) : null}
        </div>
      </div>
    </div>
  );
}
