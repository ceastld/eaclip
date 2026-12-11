import type { JSX } from "react";

/** Two explicit states, while retaining the existing boolean config value. */
export function SettingsRichTextMode(props: {
  name: string;
  value: boolean;
  disabled: boolean;
  onChange: (value: boolean) => void;
}): JSX.Element {
  return (
    <div className="settings-rich-text-mode" role="radiogroup" aria-label="富文本默认处理方式">
      {[
        { value: false, label: "保留格式" },
        { value: true, label: "仅文字" }
      ].map((option) => (
        <label
          key={option.label}
          className={`settings-choice-option${props.value === option.value ? " is-selected" : ""}${props.disabled ? " is-disabled" : ""}`}
        >
          <input
            type="radio"
            name={props.name}
            checked={props.value === option.value}
            disabled={props.disabled}
            onChange={() => props.onChange(option.value)}
          />
          {option.label}
        </label>
      ))}
    </div>
  );
}
