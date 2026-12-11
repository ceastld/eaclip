/**
 * WPF persisted colors: #AARRGGBB or #RRGGBB (alpha defaults to FF).
 */

export type ArgbParts = { a: number; r: number; g: number; b: number };

function clampByte(n: number): number {
  if (!Number.isFinite(n)) {
    return 0;
  }
  return Math.max(0, Math.min(255, Math.round(n)));
}

export function parseWpfColorHex(input: string): ArgbParts | null {
  const s = String(input ?? "").trim();
  const m = /^#([0-9a-fA-F]{8}|[0-9a-fA-F]{6})$/.exec(s);
  if (!m) {
    return null;
  }
  const hex = m[1]!;
  if (hex.length === 8) {
    const a = parseInt(hex.slice(0, 2), 16);
    const r = parseInt(hex.slice(2, 4), 16);
    const g = parseInt(hex.slice(4, 6), 16);
    const b = parseInt(hex.slice(6, 8), 16);
    if ([a, r, g, b].some((x) => Number.isNaN(x))) {
      return null;
    }
    return { a, r, g, b };
  }
  const r = parseInt(hex.slice(0, 2), 16);
  const g = parseInt(hex.slice(2, 4), 16);
  const b = parseInt(hex.slice(4, 6), 16);
  if ([r, g, b].some((x) => Number.isNaN(x))) {
    return null;
  }
  return { a: 255, r, g, b };
}

export function formatWpfColorArgb(parts: ArgbParts): string {
  const a = clampByte(parts.a);
  const r = clampByte(parts.r);
  const g = clampByte(parts.g);
  const b = clampByte(parts.b);
  const h = (n: number) => n.toString(16).toUpperCase().padStart(2, "0");
  return `#${h(a)}${h(r)}${h(g)}${h(b)}`;
}

/** <input type="color"> value: #rrggbb lowercase */
export function rgbToHtmlHex(r: number, g: number, b: number): string {
  const h = (n: number) => clampByte(n).toString(16).padStart(2, "0");
  return `#${h(r)}${h(g)}${h(b)}`;
}

export function mergeHtmlColorIntoArgb(currentSerialized: string, htmlColor: string): string {
  const base = parseWpfColorHex(currentSerialized);
  const m = /^#([0-9a-fA-F]{6})$/.exec(String(htmlColor ?? "").trim());
  if (!base || !m) {
    return currentSerialized;
  }
  const rrggbb = m[1]!;
  const r = parseInt(rrggbb.slice(0, 2), 16);
  const g = parseInt(rrggbb.slice(2, 4), 16);
  const b = parseInt(rrggbb.slice(4, 6), 16);
  if ([r, g, b].some((x) => Number.isNaN(x))) {
    return currentSerialized;
  }
  return formatWpfColorArgb({ a: base.a, r, g, b });
}
