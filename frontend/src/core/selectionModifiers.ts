/** Mouse / React mouse events with optional DOM getModifierState. */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
type ModifierClickEvent = Pick<MouseEvent, "ctrlKey" | "metaKey" | "shiftKey"> & {
  getModifierState?: (key: any) => boolean;
};

function readModifierState(event: ModifierClickEvent, key: string): boolean {
  return event.getModifierState?.(key) ?? false;
}

/**
 * Resolve selection modifier keys for list/panel clicks.
 * Prefer getModifierState so Ctrl/Shift work when the WebView has no keyboard focus (e.g. WS_EX_NOACTIVATE panel host).
 */
export function isCtrlSelectionClick(event: ModifierClickEvent): boolean {
  if (readModifierState(event, "Control") || readModifierState(event, "Meta")) {
    return true;
  }
  return event.ctrlKey || event.metaKey;
}

export function isShiftSelectionClick(event: ModifierClickEvent): boolean {
  if (readModifierState(event, "Shift")) {
    return true;
  }
  return event.shiftKey;
}
