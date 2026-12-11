import type { JSX } from "react";
import {
  normalizeUiThemeModeOption,
  type UiThemeModeOptionKey
} from "./settingsUiThemeModeField";

type ThemeThumbVariant = "auto" | "light" | "dark" | "custom";

const THEME_OPTIONS: ReadonlyArray<{
  key: UiThemeModeOptionKey;
  label: string;
  variant: ThemeThumbVariant;
}> = [
  { key: "auto", label: "跟随系统", variant: "auto" },
  { key: "light", label: "浅色", variant: "light" },
  { key: "dark", label: "深色", variant: "dark" },
  { key: "custom", label: "自定义主题", variant: "custom" }
];

function ThemeModeThumb(props: { variant: ThemeThumbVariant }): JSX.Element {
  return (
    <div className={`settings-theme-thumb settings-theme-thumb--${props.variant}`} aria-hidden="true">
      <span className="settings-theme-thumb-bar" />
      <span className="settings-theme-thumb-body">
        <span className="settings-theme-thumb-line" />
        <span className="settings-theme-thumb-line settings-theme-thumb-line--short" />
      </span>
    </div>
  );
}

type SettingsThemeModePickerProps = {
  value: string;
  onChange: (value: string) => void;
  ariaLabel: string;
};

export function SettingsThemeModePicker(props: SettingsThemeModePickerProps): JSX.Element {
  const { value, onChange, ariaLabel } = props;
  const selectedKey = normalizeUiThemeModeOption(value);

  return (
    <div className="settings-theme-mode-picker" role="group" aria-label={ariaLabel}>
      {THEME_OPTIONS.map((option) => {
        const selected = option.key === selectedKey;
        return (
          <button
            key={option.key}
            type="button"
            className={["settings-theme-mode-option", selected ? "is-selected" : ""]
              .filter(Boolean)
              .join(" ")}
            aria-pressed={selected}
            aria-label={option.label}
            onClick={() => onChange(option.key)}
          >
            <ThemeModeThumb variant={option.variant} />
            <span className="settings-theme-mode-option-label">{option.label}</span>
          </button>
        );
      })}
    </div>
  );
}
