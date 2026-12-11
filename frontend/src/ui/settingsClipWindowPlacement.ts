import type { ConfigFormFieldDto } from "../core/apiClient";

export const CLIP_CONFIG_ID = "clip";

/** Virtual settings page: global hotkeys + clip trigger fields. */
export const TRIGGER_SETTINGS_CONFIG_ID = "trigger";

/** @deprecated Use {@link TRIGGER_SETTINGS_CONFIG_ID}. */
export const HOTKEYS_SETTINGS_CONFIG_ID = TRIGGER_SETTINGS_CONFIG_ID;

export function isClipTriggerSettingsConfig(configId: string): boolean {
  return configId === CLIP_CONFIG_ID || configId === TRIGGER_SETTINGS_CONFIG_ID;
}

export const CLIP_WINDOW_PLACEMENT_KEYS = {
  unified: "ShowWindowLocation",
  keyboard: "ShowWindowLocation2"
} as const;

/** First browsable row after hidden placement fields; composite renders above it. */
export const CLIP_WINDOW_PLACEMENT_ANCHOR_FIELD = "UseWinVShortcut";

/** Rows rendered inside the composite block instead of standalone. */
export const CLIP_WINDOW_PLACEMENT_COMPOSITE_KEYS = new Set<string>([
  CLIP_WINDOW_PLACEMENT_KEYS.unified,
  CLIP_WINDOW_PLACEMENT_KEYS.keyboard
]);

export function isClipWindowPlacementCompositeField(configId: string, fieldKey: string): boolean {
  return isClipTriggerSettingsConfig(configId) && CLIP_WINDOW_PLACEMENT_COMPOSITE_KEYS.has(fieldKey);
}

export function shouldRenderClipWindowPlacementBlock(
  configId: string,
  fieldKey: string
): boolean {
  return isClipTriggerSettingsConfig(configId) && fieldKey === CLIP_WINDOW_PLACEMENT_ANCHOR_FIELD;
}

export function findClipPlacementField(
  fields: readonly ConfigFormFieldDto[],
  key: string
): ConfigFormFieldDto | undefined {
  return fields.find((f) => f.key === key);
}
