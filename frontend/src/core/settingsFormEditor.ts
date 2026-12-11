/**
 * API tokens for `ConfigFormFieldDto.formEditor`.
 * Keep in sync with `BetterClip.Core.Config.SettingsFormEditorKind` and
 * `SettingsItemMetadataReader.SerializeFormEditorKind` / `DeserializeFormEditorKind`.
 */
export const SettingsFormEditorKind = {
  Default: "default",
  Color: "color",
  Hotkey: "hotkey",
  ImageFile: "imagefile",
  ProcessNames: "processnames",
  Slider: "slider",
  NumberPresets: "numberPresets",
  FilterItems: "filterItems",
  FileMenuPaths: "fileMenuPaths"
} as const;

export type SettingsFormEditorKind = (typeof SettingsFormEditorKind)[keyof typeof SettingsFormEditorKind];

export function parseSettingsFormEditorKind(raw: unknown): SettingsFormEditorKind {
  const s = String(raw ?? "").trim().toLowerCase();
  if (s === SettingsFormEditorKind.Color) {
    return SettingsFormEditorKind.Color;
  }
  if (s === SettingsFormEditorKind.Hotkey) {
    return SettingsFormEditorKind.Hotkey;
  }
  if (s === SettingsFormEditorKind.ImageFile) {
    return SettingsFormEditorKind.ImageFile;
  }
  if (s === SettingsFormEditorKind.ProcessNames) {
    return SettingsFormEditorKind.ProcessNames;
  }
  if (s === SettingsFormEditorKind.Slider) {
    return SettingsFormEditorKind.Slider;
  }
  if (s === "numberpresets" || s === SettingsFormEditorKind.NumberPresets) {
    return SettingsFormEditorKind.NumberPresets;
  }
  if (s === "filteritems" || s === SettingsFormEditorKind.FilterItems) {
    return SettingsFormEditorKind.FilterItems;
  }
  if (s === "filemenupaths" || s === SettingsFormEditorKind.FileMenuPaths) {
    return SettingsFormEditorKind.FileMenuPaths;
  }
  return SettingsFormEditorKind.Default;
}
