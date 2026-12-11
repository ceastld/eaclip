/** Exact synthetic history sources; real process names keep their own display. */
export function syncSourcePreviewIcon(source: string): "desktop" | "phone" | undefined {
  switch (source.trim().toLowerCase()) {
    case "cliphost device sync": return "desktop";
    case "cliphost sync": return "phone";
    default: return undefined;
  }
}
