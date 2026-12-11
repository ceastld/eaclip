import type { JSX } from "react";
import {
  normalizePanelStyleValue,
  type PanelStyleOptionKey
} from "./settingsPanelStyleField";

type PanelStyleLayout = "1" | "2" | "3" | "4";

const PANEL_STYLE_OPTIONS: ReadonlyArray<{
  key: PanelStyleOptionKey;
  label: string;
  hint: string;
  layout: PanelStyleLayout;
}> = [
  { key: "panelstyle1", label: "网格", hint: "上图标、下文字，方块拼贴", layout: "1" },
  { key: "panelstyle2", label: "列表", hint: "纵向整行，适合条目多、易扫读", layout: "2" },
  { key: "panelstyle3", label: "紧凑", hint: "标签流式排列，节省横向空间", layout: "3" },
  { key: "panelstyle4", label: "图标", hint: "仅图标方阵", layout: "4" }
];

function PanelStyleThumb(props: { layout: PanelStyleLayout }): JSX.Element {
  const itemCount = props.layout === "4" ? 6 : props.layout === "2" ? 4 : 3;

  return (
    <div
      className={`panel-style-thumb panel-style-thumb--${props.layout}`}
      aria-hidden="true"
    >
      {Array.from({ length: itemCount }, (_, index) => (
        <div key={index} className="panel-style-thumb-item">
          <span className="panel-style-thumb-ico" />
          {props.layout !== "4" ? <span className="panel-style-thumb-txt" /> : null}
        </div>
      ))}
    </div>
  );
}

type PanelStylePickerProps = {
  value: string;
  onChange: (value: string) => void;
  ariaLabel: string;
};

export function PanelStylePicker(props: PanelStylePickerProps): JSX.Element {
  const { value, onChange, ariaLabel } = props;
  const selectedKey = normalizePanelStyleValue(value);

  return (
    <div className="settings-panel-style-picker" role="group" aria-label={ariaLabel}>
      {PANEL_STYLE_OPTIONS.map((option) => {
        const selected = option.key === selectedKey;
        return (
          <button
            key={option.key}
            type="button"
            className={["settings-panel-style-option", selected ? "is-selected" : ""]
              .filter(Boolean)
              .join(" ")}
            aria-pressed={selected}
            aria-label={option.label}
            title={option.hint}
            onClick={() => onChange(option.key)}
          >
            <PanelStyleThumb layout={option.layout} />
            <span className="settings-panel-style-option-label">{option.label}</span>
          </button>
        );
      })}
    </div>
  );
}
