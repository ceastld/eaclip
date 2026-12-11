/** Convert WPF #AARRGGBB or #RRGGBB to a CSS color string. */
export function wpfColorToCss(hex: string | undefined | null, fallback: string): string {
  const s = String(hex ?? "").trim();
  if (/^#[0-9A-Fa-f]{8}$/.test(s)) {
    const alpha = Number.parseInt(s.slice(1, 3), 16);
    const rgb = s.slice(3);
    if (alpha >= 255) {
      return `#${rgb}`;
    }
    const r = Number.parseInt(rgb.slice(0, 2), 16);
    const g = Number.parseInt(rgb.slice(2, 4), 16);
    const b = Number.parseInt(rgb.slice(4, 6), 16);
    return `rgba(${r}, ${g}, ${b}, ${(alpha / 255).toFixed(3)})`;
  }
  if (/^#[0-9A-Fa-f]{6}$/.test(s)) {
    return s;
  }
  return fallback;
}
