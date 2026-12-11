export const GLOBAL_CONFIG_ID = "global";

export const UI_THEME_MODE_FIELD_KEY = "UiThemeMode";

export type UiThemeModeOptionKey = "auto" | "light" | "dark" | "custom";

export function isUiThemeModeField(configId: string, fieldKey: string): boolean {
  return configId === GLOBAL_CONFIG_ID && fieldKey === UI_THEME_MODE_FIELD_KEY;
}

export function normalizeUiThemeModeOption(value: unknown): UiThemeModeOptionKey {
  const raw = String(value ?? "").trim().toLowerCase();
  if (raw === "light" || raw === "dark" || raw === "auto" || raw === "custom") {
    return raw;
  }
  return "auto";
}
