import type { JSX } from "react";
import type { ConfigFormFieldDto } from "../core/apiClient";
import { SettingsEnumPicker } from "./SettingsEnumPicker";
import { SettingsFieldHelpHint } from "./SettingsFieldHelpHint";
import { normalizeEnumSelectionItems } from "./settingsEnumField";
import {
  CLIP_WINDOW_PLACEMENT_KEYS,
  findClipPlacementField
} from "./settingsClipWindowPlacement";

const CLIP_MANUAL_PLACEMENT_TITLE = "打开剪贴板窗口时的位置";
const CLIP_MANUAL_PLACEMENT_DESCRIPTION =
  "通过 Quicker 动作、快捷键等方式打开时，窗口出现的位置；鼠标与键盘触发共用此项。";

type ClipWindowPlacementSettingsProps = {
  fields: readonly ConfigFormFieldDto[];
  onChange: (key: string, value: boolean | number | string | null) => void;
};

export function ClipWindowPlacementSettings(props: ClipWindowPlacementSettingsProps): JSX.Element {
  const { fields, onChange } = props;
  const unifiedField = findClipPlacementField(fields, CLIP_WINDOW_PLACEMENT_KEYS.unified);

  if (!unifiedField) {
    return <></>;
  }

  const options = normalizeEnumSelectionItems(unifiedField);
  const value = typeof unifiedField.value === "string" ? unifiedField.value : String(unifiedField.value ?? "");

  return (
    <article id="setting-clip-window-placement" className="settings-setting-row">
      <div className="settings-setting-stack-top">
        <div className="settings-setting-title-col">
          <div className="settings-setting-title-inner">
            <div className="settings-setting-title">{CLIP_MANUAL_PLACEMENT_TITLE}</div>
            <SettingsFieldHelpHint
              label={CLIP_MANUAL_PLACEMENT_TITLE}
              description={CLIP_MANUAL_PLACEMENT_DESCRIPTION}
            />
          </div>
        </div>
        <div className="settings-setting-control">
          <SettingsEnumPicker
            value={value}
            options={options}
            onChange={(next) => {
              onChange(CLIP_WINDOW_PLACEMENT_KEYS.unified, next);
              onChange(CLIP_WINDOW_PLACEMENT_KEYS.keyboard, next);
            }}
            ariaLabel={CLIP_MANUAL_PLACEMENT_TITLE}
            stretchClass=""
          />
        </div>
      </div>
    </article>
  );
}
