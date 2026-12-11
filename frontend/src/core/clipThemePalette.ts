/**
 * Derives Web UI CSS variables from clip background / foreground colors.
 * Logic mirrors BetterClip `ClipThemePalette` (HSV accent, WCAG luminance, RGB mixes).
 */

export interface Rgba {
  readonly r: number;
  readonly g: number;
  readonly b: number;
  readonly a: number;
}

export const CeaClipThemeChangeEvent = "cea-clip-theme-change";

const CLIP_THEME_CSS_VAR_KEYS: readonly string[] = [
  "--bg-page",
  "--text-primary",
  "--text-secondary",
  "--text-muted",
  "--surface-primary",
  "--surface-secondary",
  "--surface-tertiary",
  "--border-primary",
  "--border-secondary",
  "--border-accent",
  "--accent-top",
  "--success-color",
  "--error-color",
  "--scrollbar-track",
  "--scrollbar-thumb",
  "--scrollbar-thumb-hover",
  "--icon-dark-art-plate"
];

function clamp(value: number, min: number, max: number): number {
  return value < min ? min : value > max ? max : value;
}

function clamp01(value: number): number {
  return clamp(value, 0, 1);
}

/** Parses WPF-style #AARRGGBB, #RRGGBB, or CSS color strings (best-effort). */
export function parsePersistedColor(input: string | undefined | null, fallback: Rgba): Rgba {
  if (!input?.trim()) {
    return fallback;
  }
  const s = input.trim();
  if (!s.startsWith("#")) {
    return fallback;
  }
  const h = s.slice(1);
  try {
    if (h.length === 8) {
      const a = Number.parseInt(h.slice(0, 2), 16);
      const r = Number.parseInt(h.slice(2, 4), 16);
      const g = Number.parseInt(h.slice(4, 6), 16);
      const b = Number.parseInt(h.slice(6, 8), 16);
      if ([a, r, g, b].every((x) => Number.isFinite(x))) {
        return { r, g, b, a };
      }
    }
    if (h.length === 6) {
      const r = Number.parseInt(h.slice(0, 2), 16);
      const g = Number.parseInt(h.slice(2, 4), 16);
      const b = Number.parseInt(h.slice(4, 6), 16);
      if ([r, g, b].every((x) => Number.isFinite(x))) {
        return { r, g, b, a: 255 };
      }
    }
  } catch {
    /* fall through */
  }
  return fallback;
}

export function rgbaToCss(c: Rgba): string {
  const alpha = clamp01(c.a / 255);
  return `rgb(${Math.round(c.r)} ${Math.round(c.g)} ${Math.round(c.b)} / ${alpha})`;
}

export function mixRgba(from: Rgba, to: Rgba, amount: number): Rgba {
  const t = clamp01(amount);
  const lerp = (a: number, b: number): number => Math.round(a + (b - a) * t);
  return {
    r: lerp(from.r, to.r),
    g: lerp(from.g, to.g),
    b: lerp(from.b, to.b),
    a: lerp(from.a, to.a)
  };
}

function linearChannel(channel: number): number {
  const s = channel / 255;
  return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
}

export function relativeLuminance(c: Rgba): number {
  return (
    0.2126 * linearChannel(c.r) + 0.7152 * linearChannel(c.g) + 0.0722 * linearChannel(c.b)
  );
}

function rgbToHsv(c: Rgba): { h: number; s: number; v: number } {
  const r = c.r / 255;
  const g = c.g / 255;
  const b = c.b / 255;
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const d = max - min;
  const v = max;
  if (max < 1e-9) {
    return { h: 0, s: 0, v };
  }
  const s = d / max;
  if (d < 1e-9) {
    return { h: 0, s: 0, v };
  }
  let hh: number;
  if (Math.abs(max - r) < 1e-9) {
    hh = 60 * ((g - b) / d);
  } else if (Math.abs(max - g) < 1e-9) {
    hh = 60 * ((b - r) / d) + 120;
  } else {
    hh = 60 * ((r - g) / d) + 240;
  }
  if (hh < 0) {
    hh += 360;
  }
  if (hh >= 360) {
    hh -= 360;
  }
  return { h: hh, s, v };
}

function hsvToRgb(hDegrees: number, s: number, v: number): Rgba {
  let h = ((hDegrees % 360) + 360) % 360;
  const ss = clamp01(s);
  const vv = clamp01(v);
  const c = vv * ss;
  const x = c * (1 - Math.abs(((h / 60) % 2) - 1));
  const m = vv - c;
  const hi = Math.floor(h / 60) % 6;
  let rp = 0;
  let gp = 0;
  let bp = 0;
  switch (hi) {
    case 0:
      rp = c;
      gp = x;
      break;
    case 1:
      rp = x;
      gp = c;
      break;
    case 2:
      gp = c;
      bp = x;
      break;
    case 3:
      gp = x;
      bp = c;
      break;
    case 4:
      rp = x;
      bp = c;
      break;
    default:
      rp = c;
      bp = x;
      break;
  }
  const toByte = (d: number): number => Math.round(clamp01(d) * 255);
  return { r: toByte(rp + m), g: toByte(gp + m), b: toByte(bp + m), a: 255 };
}

function deriveAccentRgba(background: Rgba, foreground: Rgba): Rgba {
  const { h: hue, s: sat } = rgbToHsv(foreground);
  const bgLum = relativeLuminance(background);

  let accentHue: number;
  let accentSat: number;
  if (sat < 0.14) {
    accentHue = 217;
    accentSat = 0.58;
  } else {
    accentHue = hue;
    accentSat = clamp(sat + 0.12, 0.38, 0.72);
  }

  let accentVal: number;
  if (bgLum < 0.22) {
    accentVal = 0.78;
    accentSat = Math.min(accentSat, 0.62);
  } else if (bgLum < 0.45) {
    accentVal = 0.72;
  } else {
    accentVal = 0.48;
  }

  let rgb = hsvToRgb(accentHue, accentSat, accentVal);
  if (Math.abs(relativeLuminance(rgb) - bgLum) < 0.08) {
    accentVal = bgLum < 0.45 ? Math.min(1, accentVal + 0.18) : Math.max(0, accentVal - 0.15);
    rgb = hsvToRgb(accentHue, accentSat, accentVal);
  }
  return rgb;
}

export interface ClipThemeCssInput {
  readonly windowBackground?: string | null;
  readonly fontForeground?: string | null;
}

export type ClipThemeSyncInput = ClipThemeCssInput & {
  readonly uiThemeMode?: string | null;
  readonly systemTheme?: string | null;
  /** Background/theme mix 0–100 (GlobalConfig). */
  readonly windowBackgroundBlend?: number | null;
  /** Frosted-glass backdrop blur when a background image is set. */
  readonly windowBackgroundFrostedGlass?: boolean | null;
};

/**
 * Builds CSS custom property values aligned with `app.css` theme tokens.
 */
export function buildClipThemeCssVars(input: ClipThemeCssInput): Record<string, string> {
  const bg = parsePersistedColor(input.windowBackground, { r: 255, g: 255, b: 255, a: 255 });
  const fg = parsePersistedColor(input.fontForeground, { r: 0, g: 0, b: 0, a: 255 });
  const bgLum = relativeLuminance(bg);

  const surfaceSecondary = mixRgba(bg, fg, 0.09);
  const surfaceTertiary = mixRgba(bg, fg, 0.18);
  const accent = deriveAccentRgba(bg, fg);

  const textSecondary = mixRgba(fg, bg, 0.3);
  const textMuted = mixRgba(fg, bg, 0.48);

  const borderPrimary = mixRgba(surfaceSecondary, fg, 0.12);
  const borderSecondary = mixRgba(surfaceTertiary, fg, 0.2);

  const bgPage = mixRgba(bg, fg, bgLum > 0.5 ? 0.025 : 0.045);
  const accentTop = mixRgba(accent, { r: 255, g: 210, b: 76, a: 255 }, 0.38);

  const darkChrome = bgLum < 0.45;
  const success = darkChrome
    ? ({ r: 125, g: 211, b: 168, a: 255 } as const)
    : ({ r: 4, g: 120, b: 87, a: 255 } as const);
  const error = darkChrome
    ? ({ r: 255, g: 95, b: 95, a: 255 } as const)
    : ({ r: 217, g: 48, b: 37, a: 255 } as const);

  const white: Rgba = { r: 255, g: 255, b: 255, a: 255 };
  const black: Rgba = { r: 0, g: 0, b: 0, a: 255 };
  const scrollbarTrack = darkChrome ? mixRgba(bg, white, 0.06) : mixRgba(bg, black, 0.04);
  const scrollbarThumb = darkChrome ? mixRgba(scrollbarTrack, white, 0.35) : mixRgba(scrollbarTrack, black, 0.22);
  const scrollbarThumbHover = darkChrome ? mixRgba(scrollbarThumb, white, 0.18) : mixRgba(scrollbarThumb, black, 0.15);

  return {
    "--bg-page": rgbaToCss(bgPage),
    "--text-primary": rgbaToCss(fg),
    "--text-secondary": rgbaToCss(textSecondary),
    "--text-muted": rgbaToCss(textMuted),
    "--surface-primary": rgbaToCss(bg),
    "--surface-secondary": rgbaToCss(surfaceSecondary),
    "--surface-tertiary": rgbaToCss(surfaceTertiary),
    "--border-primary": rgbaToCss(borderPrimary),
    "--border-secondary": rgbaToCss(borderSecondary),
    "--border-accent": rgbaToCss(accent),
    "--accent-top": rgbaToCss(accentTop),
    "--success-color": rgbaToCss(success),
    "--error-color": rgbaToCss(error),
    "--scrollbar-track": rgbaToCss(scrollbarTrack),
    "--scrollbar-thumb": rgbaToCss(scrollbarThumb),
    "--scrollbar-thumb-hover": rgbaToCss(scrollbarThumbHover),
    "--icon-dark-art-plate": darkChrome ? "rgb(242 242 242 / 0.9)" : "transparent"
  };
}

/** Returns true when an inline override was removed. */
export function clearClipThemeCssVars(root: HTMLElement): boolean {
  let changed = false;
  for (const key of CLIP_THEME_CSS_VAR_KEYS) {
    if (root.style.getPropertyValue(key)) {
      root.style.removeProperty(key);
      changed = true;
    }
  }
  return changed;
}

/**
 * Applies derived palette when `uiThemeMode === "custom"`; otherwise clears overrides so `data-theme` presets apply.
 * Returns true when inline custom properties changed.
 */
export function syncClipThemeCssFromDto(
  input: ClipThemeSyncInput,
  root: HTMLElement = document.documentElement
): boolean {
  const mode = String(input.uiThemeMode ?? "").trim().toLowerCase();
  if (mode !== "custom") {
    return clearClipThemeCssVars(root);
  }

  const vars = buildClipThemeCssVars(input);
  let changed = false;
  for (const [k, v] of Object.entries(vars)) {
    if (root.style.getPropertyValue(k) !== v) {
      root.style.setProperty(k, v);
      changed = true;
    }
  }
  return changed;
}
