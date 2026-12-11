/** Portaled popovers that belong to in-page anchors (settings/filter panels). */
export const CLIP_PORTAL_OVERLAY_SELECTOR = [
  ".app-bottom-toolbar-settings-panel",
  ".clip-toolbar-dropdown-menu",
  ".settings-process-names-menu",
  ".settings-enum-picker-menu",
  ".clip-context-menu"
].join(", ");

export function isWithinClipPortalOverlay(target: EventTarget | null): boolean {
  return target instanceof Element && target.closest(CLIP_PORTAL_OVERLAY_SELECTOR) !== null;
}
