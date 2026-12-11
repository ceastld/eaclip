import { CeaClipThemeChangeEvent, syncClipThemeCssFromDto, type ClipThemeSyncInput } from "./clipThemePalette";
import { syncWindowBackgroundBlend } from "./clipWindowBackgroundImage";

export type UiThemeMode = "auto" | "light" | "dark" | "custom";
export type SystemThemeHint = "light" | "dark";

export function normalizeUiThemeMode(raw: string | undefined | null): UiThemeMode {
  const s = String(raw ?? "").trim().toLowerCase();
  if (s === "light" || s === "dark" || s === "auto" || s === "custom") {
    return s;
  }
  return "auto";
}

export function normalizeSystemThemeHint(raw: string | undefined | null): SystemThemeHint | null {
  const s = String(raw ?? "").trim().toLowerCase();
  if (s === "light" || s === "dark") {
    return s;
  }
  return null;
}

/** Read theme injected by WebView document-created boot script before React mounts. */
export function readBootstrappedThemeMode(): UiThemeMode {
  if (typeof document === "undefined") {
    return "auto";
  }

  return normalizeUiThemeMode(document.documentElement.getAttribute("data-theme"));
}

export function applySystemThemeHintToDocument(hint: string | undefined | null): SystemThemeHint | null {
  const normalized = normalizeSystemThemeHint(hint);
  const root = document.documentElement;
  if (normalized) {
    if (root.getAttribute("data-system-theme") !== normalized) {
      root.setAttribute("data-system-theme", normalized);
    }
  } else if (root.hasAttribute("data-system-theme")) {
    root.removeAttribute("data-system-theme");
  }

  return normalized;
}

/**
 * Bumps only when theme DOM actually changes.
 * In-flight config reads compare this so a late response cannot paint the previous theme.
 */
let themeDomRevision = 0;

export function readThemeDomRevision(): number {
  return themeDomRevision;
}

/** Applies `data-theme` and optional custom palette overrides on `document.documentElement`. */
export function applyUiThemeModeToDocument(
  mode: string | undefined | null,
  palette?: ClipThemeSyncInput
): UiThemeMode {
  const normalized = normalizeUiThemeMode(mode);
  const root = document.documentElement;
  let changed = false;
  if (root.getAttribute("data-theme") !== normalized) {
    root.setAttribute("data-theme", normalized);
    changed = true;
  }

  // Omit `systemTheme` to keep the host hint. Passing it (including null) updates the attribute.
  if (palette != null && "systemTheme" in palette) {
    const before = root.getAttribute("data-system-theme");
    applySystemThemeHintToDocument(palette.systemTheme);
    if (root.getAttribute("data-system-theme") !== before) {
      changed = true;
    }
  }

  if (
    syncClipThemeCssFromDto({
      uiThemeMode: normalized,
      windowBackground: palette?.windowBackground,
      fontForeground: palette?.fontForeground,
      systemTheme: palette?.systemTheme
    })
  ) {
    changed = true;
  }

  if (palette?.windowBackgroundBlend != null || palette?.windowBackgroundFrostedGlass != null) {
    syncWindowBackgroundBlend({
      blend: palette.windowBackgroundBlend,
      frostedGlass: palette.windowBackgroundFrostedGlass
    });
  }

  if (changed) {
    themeDomRevision += 1;
  }

  return normalized;
}

/** Host may dispatch theme before React mounts; keep DOM in sync from main entry. */
export function installEarlyUiThemeSync(): void {
  if (typeof window === "undefined") {
    return;
  }

  const onThemeMode = (event: Event): void => {
    applyUiThemeModeToDocument((event as CustomEvent<string>).detail);
  };

  const onClipTheme = (event: Event): void => {
    const detail = (event as CustomEvent<ClipThemeSyncInput>).detail;
    applyUiThemeModeToDocument(detail?.uiThemeMode, detail);
  };

  window.addEventListener("cea-theme-mode-change", onThemeMode as EventListener);
  window.addEventListener(CeaClipThemeChangeEvent, onClipTheme as EventListener);
}
