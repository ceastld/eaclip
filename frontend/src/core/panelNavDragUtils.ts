/** Resolve a panel sidebar nav row favor id at the given viewport coordinates. */
export function resolvePanelNavRowAtPoint(clientX: number, clientY: number): string | null {
  const element = document.elementFromPoint(clientX, clientY) as HTMLElement | null;
  const row = element?.closest<HTMLElement>(".panel-nav-tree-row[data-nav-favor-id]");
  return row?.dataset.navFavorId ?? null;
}
