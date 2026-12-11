import { PANEL_CONFIG_ID } from "./settingsPanelWindowPlacement";

export const PANEL_STYLE_FIELD_KEY = "PanelStyle";

export const PANEL_CONTENT_REFRESH_EVENT = "panel-content-refresh";

export const PANEL_STYLE_OPTION_KEYS = [
  "panelstyle1",
  "panelstyle2",
  "panelstyle3",
  "panelstyle4"
] as const;

export type PanelStyleOptionKey = (typeof PANEL_STYLE_OPTION_KEYS)[number];

export function isPanelStyleField(configId: string, fieldKey: string): boolean {
  return configId === PANEL_CONFIG_ID && fieldKey === PANEL_STYLE_FIELD_KEY;
}

export function normalizePanelStyleValue(value: unknown): PanelStyleOptionKey {
  const raw = String(value ?? "").trim().toLowerCase();
  if (PANEL_STYLE_OPTION_KEYS.includes(raw as PanelStyleOptionKey)) {
    return raw as PanelStyleOptionKey;
  }
  return "panelstyle2";
}

/** CSS modifier token used by `panel-page--*` (API may return PascalCase or lowercase). */
export function normalizePanelStyleClass(value: unknown): string {
  const raw = String(value ?? "").trim();
  if (!raw) {
    return "PanelStyle2";
  }

  const lower = raw.toLowerCase();
  if (/^panelstyle[1-4]$/.test(lower)) {
    return `PanelStyle${lower.slice(-1)}`;
  }

  return raw;
}

export function dispatchPanelContentRefresh(): void {
  window.dispatchEvent(new CustomEvent(PANEL_CONTENT_REFRESH_EVENT));
}
