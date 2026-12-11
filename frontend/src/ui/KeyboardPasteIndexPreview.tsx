import { createContext, useContext } from "react";
import tokens from "../../../ui-design/clip-main.tokens.json";

export function keyboardPasteIndexWidth(index: number): number {
  const p = tokens.keyboardPasteIndex;
  return index < 10 ? p.size
    : Math.max(p.size, Math.ceil(String(index + 1).length * p.ordinalDigitWidth + 2 * p.ordinalPaddingX));
}

/** Fixture state only; the preview never captures keys or reads the clipboard. */
export const KeyboardPasteIndexContext = createContext<{
  active: boolean;
  inactiveReason?: string;
} | undefined>(undefined);

export function KeyboardPasteIndexPreview({ index }: { index: number }): JSX.Element | null {
  const state = useContext(KeyboardPasteIndexContext);
  // The live route maps 0 to slot ten, after the visible 1–9 shortcuts.
  const key = "1234567890"[index];
  if (!state) return null;
  const shortcut = key !== undefined;
  const active = shortcut && state.active;
  const label = key ?? String(index + 1);
  const description = !shortcut ? undefined : active
    ? `按 ${key} 粘贴此条。外部开始打字后退出数字接管；数字开头请先按 Esc。`
    : `数字键粘贴已暂停：${state.inactiveReason}`;
  return <span className={`keyboard-paste-index${active ? " is-active" : ""}${shortcut ? "" : " is-ordinal"}`}
    data-active={active} data-shortcut={shortcut} title={description}
    aria-label={description ?? `第 ${label} 条`}>{label}</span>;
}
