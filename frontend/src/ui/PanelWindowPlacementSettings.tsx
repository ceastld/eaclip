import type { JSX } from "react";
import type { ConfigFormFieldDto } from "../core/apiClient";
import { SettingsEnumPicker } from "./SettingsEnumPicker";
import { SettingsFieldHelpHint } from "./SettingsFieldHelpHint";
import { normalizeEnumSelectionItems } from "./settingsEnumField";
import {
  findPanelPlacementField,
  PANEL_WINDOW_PLACEMENT_KEYS
} from "./settingsPanelWindowPlacement";

/** Display copy for the composite row (overrides legacy API labels such as「1鼠标触发的窗口位置」). */
const PANEL_MANUAL_PLACEMENT_TITLE = "打开超级面板时的位置";
const PANEL_MANUAL_PLACEMENT_DESCRIPTION =
  "通过 Quicker 动作、快捷键等方式打开时，窗口出现的位置；鼠标与键盘触发共用此项。";

type PanelWindowPlacementSettingsProps = {
  fields: readonly ConfigFormFieldDto[];
  onChange: (key: string, value: boolean | number | string | null) => void;
};

export function PanelWindowPlacementSettings(props: PanelWindowPlacementSettingsProps): JSX.Element {
  const { fields, onChange } = props;
  const unifiedField = findPanelPlacementField(fields, PANEL_WINDOW_PLACEMENT_KEYS.unified);

  if (!unifiedField) {
    return <></>;
  }

  const options = normalizeEnumSelectionItems(unifiedField);
  const value = typeof unifiedField.value === "string" ? unifiedField.value : String(unifiedField.value ?? "");

  return (
    <article id="setting-panel-window-placement" className="settings-setting-row">
      <div className="settings-setting-stack-top">
        <div className="settings-setting-title-col">
          <div className="settings-setting-title-inner">
            <div className="settings-setting-title">{PANEL_MANUAL_PLACEMENT_TITLE}</div>
            <SettingsFieldHelpHint
              label={PANEL_MANUAL_PLACEMENT_TITLE}
              description={PANEL_MANUAL_PLACEMENT_DESCRIPTION}
            />
          </div>
        </div>
        <div className="settings-setting-control">
          <SettingsEnumPicker
            value={value}
            options={options}
            onChange={(next) => {
              onChange(PANEL_WINDOW_PLACEMENT_KEYS.unified, next);
              onChange(PANEL_WINDOW_PLACEMENT_KEYS.keyboardMirror, next);
            }}
            ariaLabel={PANEL_MANUAL_PLACEMENT_TITLE}
            stretchClass=""
          />
        </div>
      </div>
    </article>
  );
}
