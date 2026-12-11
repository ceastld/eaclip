const PANEL_NAV_TREE_EXPANDED_STORAGE_KEY = "intellitools.panel.navTreeExpandedIds";

export function loadPanelNavTreeExpandedIds(): Set<string> {
  try {
    const raw = localStorage.getItem(PANEL_NAV_TREE_EXPANDED_STORAGE_KEY);
    if (!raw) {
      return new Set();
    }
    const data = JSON.parse(raw) as unknown;
    if (!Array.isArray(data)) {
      return new Set();
    }
    return new Set(
      data.filter((x): x is string => typeof x === "string" && x.trim().length > 0)
    );
  } catch {
    return new Set();
  }
}

export function savePanelNavTreeExpandedIds(ids: Set<string>): void {
  try {
    localStorage.setItem(PANEL_NAV_TREE_EXPANDED_STORAGE_KEY, JSON.stringify([...ids]));
  } catch {
    // ignore quota / private browsing
  }
}

export function prunePanelNavTreeExpandedIds(
  ids: Set<string>,
  validFolderIds: ReadonlySet<string>
): Set<string> {
  const next = new Set<string>();
  for (const id of ids) {
    if (validFolderIds.has(id)) {
      next.add(id);
    }
  }
  return next;
}
