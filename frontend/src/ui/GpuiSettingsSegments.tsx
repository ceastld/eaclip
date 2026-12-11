import type { KeyboardEvent } from "react";
import "./GpuiSettingsSegments.css";

export type SettingsChoice<T extends string | number> = { value: T; label: string; description: string };

export function GpuiSettingsSegments<T extends string | number>({ label, value, options, onChange }: {
  label: string; value: T; options: readonly SettingsChoice<T>[]; onChange: (value: T) => void;
}) {
  const selected = Math.max(0, options.findIndex((option) => option.value === value));
  const keydown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey || !options.length) return;
    let next = selected;
    switch (event.key) {
      case "ArrowLeft": next = (selected + options.length - 1) % options.length; break;
      case "ArrowRight": next = (selected + 1) % options.length; break;
      default: return;
    }
    event.preventDefault(); event.stopPropagation();
    onChange(options[next].value);
    event.currentTarget.querySelectorAll<HTMLButtonElement>("button")[next]?.focus();
  };
  return <div className="gpui-settings-segments" role="radiogroup" aria-label={label} onKeyDown={keydown}>
    {options.map((option, index) => <button key={option.value} type="button" role="radio"
      aria-checked={value === option.value} tabIndex={index === selected ? 0 : -1}
      title={option.description} onClick={() => onChange(option.value)}>{option.label}</button>)}
  </div>;
}
