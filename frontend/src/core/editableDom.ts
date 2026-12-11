/** IME key events belong to the composition, including legacy ProcessKey events. */
export function isComposingKeyboardEvent(event: { isComposing?: boolean; keyCode?: number }): boolean {
  return event.isComposing === true || event.keyCode === 229;
}

/**
 * True when the element is a text-editing target (aligns with ClipboardPage keyboard routing).
 */
export function isEditableTextKeyboardTarget(target: EventTarget | null): boolean {
  const el = target instanceof HTMLElement ? target : null;
  if (!el) {
    return false;
  }
  // CodeMirror may focus internal nodes that are not plain INPUT/TEXTAREA; treat the whole editor as text editing.
  if (el.closest(".cm-editor") != null) {
    return true;
  }
  if (el.isContentEditable) {
    return true;
  }
  const tag = el.tagName;
  if (tag === "TEXTAREA" || tag === "SELECT") {
    return true;
  }
  if (tag !== "INPUT") {
    return false;
  }
  const type = (el as HTMLInputElement).type;
  return (
    type !== "button" &&
    type !== "checkbox" &&
    type !== "color" &&
    type !== "file" &&
    type !== "hidden" &&
    type !== "image" &&
    type !== "radio" &&
    type !== "reset" &&
    type !== "submit"
  );
}
