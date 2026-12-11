import type { ConfigFormFieldDto } from "../core/apiClient";

export const PANEL_CONFIG_ID = "panel";

export const PANEL_WINDOW_PLACEMENT_KEYS = {
  unified: "ShowWindowLocation1",
  keyboardMirror: "ShowWindowLocation2"
} as const;

/** First browsable row in trigger group; composite block renders above it. */
export const PANEL_WINDOW_PLACEMENT_ANCHOR_FIELD = "FolderDefaultClickAction";

export const PANEL_WINDOW_PLACEMENT_COMPOSITE_KEYS = new Set<string>([
  PANEL_WINDOW_PLACEMENT_KEYS.unified,
  PANEL_WINDOW_PLACEMENT_KEYS.keyboardMirror
]);

export function isPanelWindowPlacementCompositeField(configId: string, fieldKey: string): boolean {
  return configId === PANEL_CONFIG_ID && PANEL_WINDOW_PLACEMENT_COMPOSITE_KEYS.has(fieldKey);
}

export function shouldRenderPanelWindowPlacementBlock(configId: string, fieldKey: string): boolean {
  return configId === PANEL_CONFIG_ID && fieldKey === PANEL_WINDOW_PLACEMENT_ANCHOR_FIELD;
}

export function findPanelPlacementField(
  fields: readonly ConfigFormFieldDto[],
  key: string
): ConfigFormFieldDto | undefined {
  return fields.find((f) => f.key === key);
}
