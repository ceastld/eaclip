const MAIN_HOST_SETTINGS_CATALOG_EVENT = "main-host-settings-catalog-change";

/** Used until SettingsPage or shell bootstrap publishes the live catalog. */
export const MAIN_HOST_SETTINGS_CATALOG_FALLBACK_IDS = [
  "global",
  "trigger",
  "quickPaste",
  "clip",
  "panel",
  "menu_global",
  "menu_file",
  "user",
  "textAction"
] as const;

let catalogConfigIds: readonly string[] = [];

type MainHostSettingsCatalogListener = (configIds: readonly string[]) => void;

const listeners = new Set<MainHostSettingsCatalogListener>();

function emitCatalog(): void {
  window.dispatchEvent(new CustomEvent(MAIN_HOST_SETTINGS_CATALOG_EVENT, { detail: catalogConfigIds }));
  for (const listener of listeners) {
    listener(catalogConfigIds);
  }
}

/** Keep sidebar populated when catalog has not loaded yet. */
export function resolveMainHostSidebarCatalogIds(published: readonly string[]): readonly string[] {
  return published.length > 0 ? published : MAIN_HOST_SETTINGS_CATALOG_FALLBACK_IDS;
}

/** Publishes available settings catalog ids for main-host sidebar composition. */
export function publishMainHostSettingsCatalog(configIds: readonly string[]): void {
  if (configIds.length === 0) {
    return;
  }

  catalogConfigIds = configIds;
  emitCatalog();
}

export function getMainHostSettingsCatalogIds(): readonly string[] {
  return catalogConfigIds;
}

export function subscribeMainHostSettingsCatalog(listener: MainHostSettingsCatalogListener): () => void {
  listeners.add(listener);
  listener(catalogConfigIds);
  return () => {
    listeners.delete(listener);
  };
}
