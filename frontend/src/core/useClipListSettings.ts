import { useCallback, useEffect, useRef, useState } from "react";
import type { ClipConfigDto } from "./apiClient";
import { clipApi } from "./apiClient";
import { onBridgeEvent } from "../bridge/hostClient";
import type { ClipListExecuteMode } from "./clipHostExecutionContext";
import { normalizeClipListExecuteMode } from "./clipHostExecutionContext";
import {
  normalizeClipHostDismissBehavior,
  type ClipHostDismissBehavior
} from "./clipHostDismissBehavior";
import { CeaClipHostClearFiltersEvent } from "./clipHostClearFilters";
import { subscribeClipHostVisibility } from "./clipHostVisibility";
import {
  getClipHostWindowState,
  postClipHostWindowAction,
  subscribeClipHostWindowState
} from "./clipHostWindowBridge";
import { isWithinClipPortalOverlay } from "./clipPortalOverlay";
import {
  DEFAULT_CLIP_LIST_IMAGE_PREVIEW_MAX_HEIGHT_PX,
  normalizeClipListImagePreviewMaxHeightPx,
  normalizeClipListLayoutDensity,
  type ClipListLayoutDensity
} from "./clipListLayoutConfig";
import {
  appearanceSlotFromLegacyDisplayMode,
  CLIP_LIST_APPEARANCE_CUSTOM_DEFAULT,
  normalizeClipListCustomAppearance,
  resolveClipListAppearance,
  type ClipListAppearance,
  type ClipListAppearanceSlot
} from "./clipListAppearanceConfig";

const CLIP_HOST_WEBVIEW_RESUME_EVENT = "clip-host-webview-resume";

export type UseClipListSettingsOptions = {
  onError?: (message: string) => void;
  /** Clipboard-only: dismiss hover preview when the setting is turned off. */
  onImageHoverPreviewDisabled?: () => void;
  /**
   * When false (KeepAlive page not on the active route), close the settings popup
   * so it cannot stay open orphaned under another tab.
   */
  isActiveRoute?: boolean;
};

export function useClipListSettings(options: UseClipListSettingsOptions = {}) {
  const { onError, onImageHoverPreviewDisabled, isActiveRoute } = options;

  const [clipListLayoutDensity, setClipListLayoutDensity] = useState<ClipListLayoutDensity>("compact");
  const [appearanceSlot, setAppearanceSlot] = useState<ClipListAppearanceSlot>("standard");
  const [customAppearance, setCustomAppearance] = useState<ClipListAppearance>(CLIP_LIST_APPEARANCE_CUSTOM_DEFAULT);
  const [clipListImagePreviewMaxHeightPx, setClipListImagePreviewMaxHeightPx] = useState(
    normalizeClipListImagePreviewMaxHeightPx(undefined)
  );
  const [clipListExecuteMode, setClipListExecuteMode] = useState<ClipListExecuteMode>(1);
  const [enableNoFocusMode, setEnableNoFocusMode] = useState(true);
  const [usingNumberKeyToPaste, setUsingNumberKeyToPaste] = useState(true);
  const configPushRevisionRef = useRef(0);
  const [dismissBehavior, setDismissBehavior] = useState<ClipHostDismissBehavior>("hide");
  const [separatePinnedUi, setSeparatePinnedUi] = useState(false);
  const [clipListTabMode, setClipListTabMode] = useState<NonNullable<ClipConfigDto["clipListTabMode"]>>("default");
  const [clipListImageHoverPreviewEnabled, setClipListImageHoverPreviewEnabled] = useState(false);
  const [bottomToolbarSettingsOpen, setBottomToolbarSettingsOpen] = useState(false);

  const bottomToolbarSettingsPopupRef = useRef<HTMLDivElement>(null);

  const reportError = useCallback(
    (message: string): void => {
      onError?.(message);
    },
    [onError]
  );

  const applyFromConfig = useCallback((config: ClipConfigDto): void => {
    setClipListExecuteMode(normalizeClipListExecuteMode(config.clipListExecuteMode));
    setSeparatePinnedUi(config.clipListSeparatePinnedUi === true);
    const mode = config.clipListTabMode;
    setClipListTabMode(mode === "icons" || mode === "iconText" ? mode : "default");
    setClipListImageHoverPreviewEnabled(config.clipListImageHoverPreviewEnabled === true);
    setClipListImagePreviewMaxHeightPx(
      normalizeClipListImagePreviewMaxHeightPx(config.clipListImagePreviewMaxHeightPx)
    );
    setClipListLayoutDensity(normalizeClipListLayoutDensity(config.clipListLayoutDensity));
    setAppearanceSlot(appearanceSlotFromLegacyDisplayMode(config.clipListAppearanceSlot, config.clipListDisplayMode));
    setCustomAppearance(normalizeClipListCustomAppearance(config.clipListCustomAppearance));
    setDismissBehavior(normalizeClipHostDismissBehavior(config.dismissBehavior ?? (config.enableEdgeHide === true ? "edgeHide" : "hide")));
    setEnableNoFocusMode(config.enableNoFocusMode !== false);
    setUsingNumberKeyToPaste(config.usingNumberKeyToPaste !== false);
  }, []);

  useEffect(() => onBridgeEvent("clipConfigChanged", (data) => {
    if (!data || typeof data !== "object" || typeof (data as ClipConfigDto).usingNumberKeyToPaste !== "boolean") return;
    configPushRevisionRef.current++;
    applyFromConfig(data as ClipConfigDto);
  }), [applyFromConfig]);

  // A push received while an initial GET is pending wins over its stale reply.
  const beginConfigRead = useCallback(() => {
    const revision = configPushRevisionRef.current;
    return (config: ClipConfigDto) => {
      if (revision === configPushRevisionRef.current) applyFromConfig(config);
    };
  }, [applyFromConfig]);

  const handleClipListLayoutDensityChange = useCallback(
    async (next: ClipListLayoutDensity): Promise<void> => {
      const normalized = normalizeClipListLayoutDensity(next);
      if (normalized === clipListLayoutDensity) {
        return;
      }
      setClipListLayoutDensity(normalized);
      try {
        const c = await clipApi.getConfig();
        await clipApi.updateConfig({ ...c, clipListLayoutDensity: normalized });
      } catch (err) {
        reportError((err as Error).message);
        try {
          const cfg = await clipApi.getConfig();
          setClipListLayoutDensity(normalizeClipListLayoutDensity(cfg.clipListLayoutDensity));
        } catch {
          setClipListLayoutDensity("compact");
        }
      }
    },
    [clipListLayoutDensity, reportError]
  );

  const handleClipListAppearanceSlotChange = useCallback(
    async (next: ClipListAppearanceSlot): Promise<void> => {
      if (next === appearanceSlot) {
        return;
      }
      setAppearanceSlot(next);
      try {
        const c = await clipApi.getConfig();
        await clipApi.updateConfig({ ...c, clipListAppearanceSlot: next });
      } catch (err) {
        reportError((err as Error).message);
        try {
          const cfg = await clipApi.getConfig();
          setAppearanceSlot(
            appearanceSlotFromLegacyDisplayMode(cfg.clipListAppearanceSlot, cfg.clipListDisplayMode)
          );
        } catch {
          setAppearanceSlot("standard");
        }
      }
    },
    [appearanceSlot, reportError]
  );

  const persistCustomAppearance = useCallback(
    async (nextCustom: ClipListAppearance): Promise<void> => {
      setCustomAppearance(nextCustom);
      setAppearanceSlot("custom");
      try {
        const c = await clipApi.getConfig();
        await clipApi.updateConfig({
          ...c,
          clipListAppearanceSlot: "custom",
          clipListCustomAppearance: nextCustom
        });
      } catch (err) {
        reportError((err as Error).message);
        try {
          const cfg = await clipApi.getConfig();
          setAppearanceSlot(
            appearanceSlotFromLegacyDisplayMode(cfg.clipListAppearanceSlot, cfg.clipListDisplayMode)
          );
          setCustomAppearance(normalizeClipListCustomAppearance(cfg.clipListCustomAppearance));
        } catch {
          setAppearanceSlot("custom");
          setCustomAppearance(CLIP_LIST_APPEARANCE_CUSTOM_DEFAULT);
        }
      }
    },
    [reportError]
  );

  const handleCustomAppearanceChange = useCallback(
    async (partial: Partial<ClipListAppearance>): Promise<void> => {
      await persistCustomAppearance({ ...customAppearance, ...partial });
    },
    [customAppearance, persistCustomAppearance]
  );

  const handleCopyPresetToCustom = useCallback(
    async (source: ClipListAppearance): Promise<void> => {
      await persistCustomAppearance({ ...source });
    },
    [persistCustomAppearance]
  );

  const handleClipListImagePreviewMaxHeightChange = useCallback(
    async (next: number): Promise<void> => {
      const normalized = normalizeClipListImagePreviewMaxHeightPx(next);
      if (normalized === clipListImagePreviewMaxHeightPx) {
        return;
      }
      setClipListImagePreviewMaxHeightPx(normalized);
      try {
        const c = await clipApi.getConfig();
        await clipApi.updateConfig({ ...c, clipListImagePreviewMaxHeightPx: normalized });
      } catch (err) {
        reportError((err as Error).message);
        try {
          const cfg = await clipApi.getConfig();
          setClipListImagePreviewMaxHeightPx(
            normalizeClipListImagePreviewMaxHeightPx(cfg.clipListImagePreviewMaxHeightPx)
          );
        } catch {
          setClipListImagePreviewMaxHeightPx(DEFAULT_CLIP_LIST_IMAGE_PREVIEW_MAX_HEIGHT_PX);
        }
      }
    },
    [clipListImagePreviewMaxHeightPx, reportError]
  );

  const handleClipListExecuteModeChange = useCallback(
    async (next: ClipListExecuteMode): Promise<void> => {
      setClipListExecuteMode(next);
      try {
        const c = await clipApi.getConfig();
        await clipApi.updateConfig({ ...c, clipListExecuteMode: next });
      } catch (err) {
        reportError((err as Error).message);
        try {
          const c = await clipApi.getConfig();
          setClipListExecuteMode(normalizeClipListExecuteMode(c.clipListExecuteMode));
        } catch {
          setClipListExecuteMode(1);
        }
      }
    },
    [reportError]
  );

  const handleSeparatePinnedUiChange = useCallback(
    async (next: boolean): Promise<void> => {
      setSeparatePinnedUi(next);
      try {
        const c = await clipApi.getConfig();
        await clipApi.updateConfig({ ...c, clipListSeparatePinnedUi: next });
      } catch (err) {
        reportError((err as Error).message);
        try {
          const c = await clipApi.getConfig();
          setSeparatePinnedUi(c.clipListSeparatePinnedUi === true);
        } catch {
          setSeparatePinnedUi(false);
        }
      }
    },
    [reportError]
  );

  const handleClipListImageHoverPreviewChange = useCallback(
    async (next: boolean): Promise<void> => {
      setClipListImageHoverPreviewEnabled(next);
      if (!next) {
        onImageHoverPreviewDisabled?.();
      }
      try {
        const c = await clipApi.getConfig();
        await clipApi.updateConfig({ ...c, clipListImageHoverPreviewEnabled: next });
      } catch (err) {
        reportError((err as Error).message);
        try {
          const c = await clipApi.getConfig();
          setClipListImageHoverPreviewEnabled(c.clipListImageHoverPreviewEnabled === true);
        } catch {
          setClipListImageHoverPreviewEnabled(false);
        }
      }
    },
    [onImageHoverPreviewDisabled, reportError]
  );

  const handleDismissBehaviorChange = useCallback(
    async (next: ClipHostDismissBehavior): Promise<void> => {
      const normalized = normalizeClipHostDismissBehavior(next);
      if (normalized === dismissBehavior) {
        return;
      }

      setDismissBehavior(normalized);
      try {
        const c = await clipApi.getConfig();
        await clipApi.updateConfig({
          ...c,
          dismissBehavior: normalized,
          enableEdgeHide: normalized === "edgeHide"
        });
      } catch (err) {
        reportError((err as Error).message);
        try {
          const cfg = await clipApi.getConfig();
          setDismissBehavior(
            normalizeClipHostDismissBehavior(cfg.dismissBehavior ?? (cfg.enableEdgeHide === true ? "edgeHide" : "hide"))
          );
        } catch {
          setDismissBehavior(dismissBehavior);
        }
      }
    },
    [dismissBehavior, reportError]
  );

  const handleEnableNoFocusModeChange = useCallback(
    async (next: boolean): Promise<void> => {
      setEnableNoFocusMode(next);
      try {
        const c = await clipApi.getConfig();
        await clipApi.updateConfig({ ...c, enableNoFocusMode: next });
      } catch (err) {
        reportError((err as Error).message);
        try {
          const cfg = await clipApi.getConfig();
          setEnableNoFocusMode(cfg.enableNoFocusMode !== false);
        } catch {
          setEnableNoFocusMode(true);
        }
      }
    },
    [reportError]
  );

  useEffect(() => {
    postClipHostWindowAction("setSpaModalOpen", bottomToolbarSettingsOpen);
  }, [bottomToolbarSettingsOpen]);

  useEffect(() => {
    if (!bottomToolbarSettingsOpen) {
      return;
    }
    const onPointerDown = (event: globalThis.MouseEvent): void => {
      const target = event.target as Node | null;
      if (isWithinClipPortalOverlay(target)) {
        return;
      }
      if (bottomToolbarSettingsPopupRef.current && target && !bottomToolbarSettingsPopupRef.current.contains(target)) {
        setBottomToolbarSettingsOpen(false);
      }
    };
    const onEscape = (event: globalThis.KeyboardEvent): void => {
      if (event.key === "Escape") {
        setBottomToolbarSettingsOpen(false);
      }
    };
    document.addEventListener("mousedown", onPointerDown);
    window.addEventListener("keydown", onEscape);
    return () => {
      document.removeEventListener("mousedown", onPointerDown);
      window.removeEventListener("keydown", onEscape);
    };
  }, [bottomToolbarSettingsOpen]);

  /** Close when the KeepAlive page is no longer the active route. */
  useEffect(() => {
    if (isActiveRoute === false) {
      setBottomToolbarSettingsOpen(false);
    }
  }, [isActiveRoute]);

  /**
   * Auto-dismiss so the centered popup never stays orphaned after hide/fold/show.
   * Fires on: host IsVisible, document visibility, WebView resume, clear-filters-on-hide,
   * and fold collapse / re-expand (isCollapsed).
   */
  useEffect(() => {
    if (!bottomToolbarSettingsOpen) {
      return;
    }

    const close = (): void => {
      setBottomToolbarSettingsOpen(false);
    };

    let sawCollapsed = getClipHostWindowState()?.isCollapsed === true;
    if (sawCollapsed) {
      close();
      return;
    }

    const onDocumentVisibilityChange = (): void => {
      // Hidden: dismiss with the host. Visible again: dismiss on reopen so spaModalOpen clears.
      close();
    };
    const onResume = (): void => {
      close();
    };
    const onClearFiltersWhileHide = (): void => {
      close();
    };

    document.addEventListener("visibilitychange", onDocumentVisibilityChange);
    window.addEventListener(CLIP_HOST_WEBVIEW_RESUME_EVENT, onResume);
    window.addEventListener(CeaClipHostClearFiltersEvent, onClearFiltersWhileHide);
    const unsubscribeHostVisibility = subscribeClipHostVisibility(() => {
      // Both hide and re-show: never leave the modal open across host sessions.
      close();
    });
    const unsubscribeWindowState = subscribeClipHostWindowState((detail) => {
      if (detail.isCollapsed === undefined) {
        return;
      }
      const collapsed = detail.isCollapsed === true;
      if (collapsed === sawCollapsed) {
        return;
      }
      sawCollapsed = collapsed;
      close();
    });

    return () => {
      document.removeEventListener("visibilitychange", onDocumentVisibilityChange);
      window.removeEventListener(CLIP_HOST_WEBVIEW_RESUME_EVENT, onResume);
      window.removeEventListener(CeaClipHostClearFiltersEvent, onClearFiltersWhileHide);
      unsubscribeHostVisibility();
      unsubscribeWindowState();
    };
  }, [bottomToolbarSettingsOpen]);

  return {
    clipListLayoutDensity,
    appearanceSlot,
    customAppearance,
    resolvedAppearance: resolveClipListAppearance(appearanceSlot, customAppearance),
    clipListImagePreviewMaxHeightPx,
    clipListExecuteMode,
    enableNoFocusMode,
    usingNumberKeyToPaste,
    dismissBehavior,
    separatePinnedUi,
    clipListTabMode,
    clipListImageHoverPreviewEnabled,
    bottomToolbarSettingsOpen,
    setBottomToolbarSettingsOpen,
    bottomToolbarSettingsPopupRef,
    beginConfigRead,
    handleClipListLayoutDensityChange,
    handleClipListAppearanceSlotChange,
    handleCustomAppearanceChange,
    handleCopyPresetToCustom,
    handleClipListImagePreviewMaxHeightChange,
    handleClipListExecuteModeChange,
    handleSeparatePinnedUiChange,
    handleClipListImageHoverPreviewChange,
    handleDismissBehaviorChange,
    handleEnableNoFocusModeChange
  };
}
