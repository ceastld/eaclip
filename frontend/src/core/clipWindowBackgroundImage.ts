import { getApiBase } from "./localBackendEndpoint";

export const CeaWindowBackgroundImageChangeEvent = "cea-window-background-image-change";

export const WINDOW_BACKGROUND_IMAGE_CSS_VAR = "--window-background-image-url";
export const WINDOW_BACKGROUND_IMAGE_ROOT_CLASS = "has-window-background-image";
export const WINDOW_BACKGROUND_FROST_ROOT_CLASS = "has-window-background-frost";
export const WINDOW_BACKGROUND_IMAGE_OPACITY_CSS_VAR = "--window-background-image-opacity";
export const WINDOW_BACKGROUND_OVERLAY_STRENGTH_CSS_VAR = "--window-background-overlay-strength";

/** Default mix: bias toward visible background (GlobalConfig.WindowBackgroundBlend). */
export const DEFAULT_WINDOW_BACKGROUND_BLEND = 70;
export const DEFAULT_WINDOW_BACKGROUND_FROSTED_GLASS = true;

const backgroundImageLoadRevision = new WeakMap<HTMLElement, number>();

function nextBackgroundImageLoad(root: HTMLElement): number {
  const revision = (backgroundImageLoadRevision.get(root) ?? 0) + 1;
  backgroundImageLoadRevision.set(root, revision);
  return revision;
}

export interface WindowBackgroundBlendOptions {
  /** Single mix 0–100: 0 = theme, 100 = background image. */
  blend?: number | null;
  /** Optional frosted-glass backdrop blur on the shell. */
  frostedGlass?: boolean | null;
}

function clampInt(value: number, min: number, max: number): number {
  if (!Number.isFinite(value)) {
    return min;
  }
  return Math.min(max, Math.max(min, Math.round(value)));
}

export function normalizeWindowBackgroundBlend(value: number | null | undefined): number {
  if (value == null || !Number.isFinite(value)) {
    return DEFAULT_WINDOW_BACKGROUND_BLEND;
  }
  return clampInt(value, 0, 100);
}

export function normalizeWindowBackgroundFrostedGlass(value: boolean | null | undefined): boolean {
  if (value == null) {
    return DEFAULT_WINDOW_BACKGROUND_FROSTED_GLASS;
  }
  return Boolean(value);
}

/**
 * Maps mix 0–100 → image opacity + theme overlay strength.
 * 0 → faint image / strong glass; 100 → strong image / light glass (floor for readability).
 */
export function resolveWindowBackgroundBlendTokens(blend: number): {
  imageOpacity: number;
  overlayStrength: number;
} {
  const t = normalizeWindowBackgroundBlend(blend) / 100;
  return {
    imageOpacity: 0.15 + 0.85 * t,
    overlayStrength: 1 - 0.85 * t
  };
}

export function syncWindowBackgroundFrostedGlass(
  enabled: boolean | null | undefined,
  root: HTMLElement = document.documentElement
): void {
  const on = normalizeWindowBackgroundFrostedGlass(enabled);
  root.classList.toggle(WINDOW_BACKGROUND_FROST_ROOT_CLASS, on);
}

/**
 * Applies background-image blend CSS variables on the document root.
 * Safe to call without an image path (only adjusts visibility tokens).
 */
export function syncWindowBackgroundBlend(
  options: WindowBackgroundBlendOptions | null | undefined,
  root: HTMLElement = document.documentElement
): void {
  const tokens = resolveWindowBackgroundBlendTokens(options?.blend ?? DEFAULT_WINDOW_BACKGROUND_BLEND);
  root.style.setProperty(WINDOW_BACKGROUND_IMAGE_OPACITY_CSS_VAR, String(tokens.imageOpacity));
  root.style.setProperty(WINDOW_BACKGROUND_OVERLAY_STRENGTH_CSS_VAR, String(tokens.overlayStrength));
  if (options != null && options.frostedGlass !== undefined && options.frostedGlass !== null) {
    syncWindowBackgroundFrostedGlass(options.frostedGlass, root);
  }
}

export function buildWindowBackgroundImageApiUrl(cacheVersion?: string | null): string {
  const base = getApiBase().replace(/\/$/, "");
  const v = String(cacheVersion ?? "").trim();
  return v.length > 0
    ? `${base}/clip/ui/window-background-image?v=${encodeURIComponent(v)}`
    : `${base}/clip/ui/window-background-image`;
}

/**
 * Applies or clears full-page background image for ClipHost WebView shell (html root).
 */
export function syncWindowBackgroundImageFromPath(
  path: string | null | undefined,
  root: HTMLElement = document.documentElement,
  blend?: WindowBackgroundBlendOptions | null
): void {
  const revision = nextBackgroundImageLoad(root);
  if (blend != null) {
    syncWindowBackgroundBlend(blend, root);
  }

  const trimmed = String(path ?? "").trim();
  if (!trimmed) {
    clearWindowBackgroundImage(root, /* keepBlend */ true);
    return;
  }

  const url = buildWindowBackgroundImageApiUrl(trimmed);
  const nextValue = `url("${url}")`;
  const currentValue = root.style.getPropertyValue(WINDOW_BACKGROUND_IMAGE_CSS_VAR).trim();
  if (root.classList.contains(WINDOW_BACKGROUND_IMAGE_ROOT_CLASS) && currentValue === nextValue) {
    return;
  }

  const probe = new Image();
  probe.onload = () => {
    if (backgroundImageLoadRevision.get(root) !== revision) return;
    root.style.setProperty(WINDOW_BACKGROUND_IMAGE_CSS_VAR, nextValue);
    root.classList.add(WINDOW_BACKGROUND_IMAGE_ROOT_CLASS);
  };
  probe.onerror = () => {
    if (backgroundImageLoadRevision.get(root) !== revision) return;
    clearWindowBackgroundImage(root, /* keepBlend */ true);
  };
  probe.src = url;
}

export function clearWindowBackgroundImage(
  root: HTMLElement = document.documentElement,
  keepBlend = false
): void {
  nextBackgroundImageLoad(root);
  root.classList.remove(WINDOW_BACKGROUND_IMAGE_ROOT_CLASS);
  root.style.removeProperty(WINDOW_BACKGROUND_IMAGE_CSS_VAR);
  if (!keepBlend) {
    root.classList.remove(WINDOW_BACKGROUND_FROST_ROOT_CLASS);
    root.style.removeProperty(WINDOW_BACKGROUND_IMAGE_OPACITY_CSS_VAR);
    root.style.removeProperty(WINDOW_BACKGROUND_OVERLAY_STRENGTH_CSS_VAR);
  }
}

export function dispatchWindowBackgroundImageChange(path: string | null | undefined): void {
  window.dispatchEvent(
    new CustomEvent(CeaWindowBackgroundImageChangeEvent, {
      detail: String(path ?? "").trim()
    })
  );
}
