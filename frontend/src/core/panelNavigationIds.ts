/** Virtual folder id: root-level non-folder favorites (no parent directory). */
export const PANEL_DETACHED_ORPHANS_FOLDER_ID = "__cea:detached-orphans";

export const PANEL_DETACHED_ORPHANS_TITLE = "独立收藏";

export function isPanelDetachedOrphansView(folderId: string | null | undefined): boolean {
  return folderId === PANEL_DETACHED_ORPHANS_FOLDER_ID;
}
