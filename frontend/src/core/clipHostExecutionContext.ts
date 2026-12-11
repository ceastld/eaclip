const SOURCE_WINDOW_HANDLE_KEY = "__INTELLITOOLS_SOURCE_WINDOW_HANDLE";

/** Matches server / WPF: 1 = single-click paste, 2 = copy then double-click paste, 3 = double-click paste only */
export type ClipListExecuteMode = 1 | 2 | 3;

export function normalizeClipListExecuteMode(raw: unknown): ClipListExecuteMode {
  if (raw === 2 || raw === 3) {
    return raw;
  }
  return 1;
}

export function getExecutionSourceHandle(): number | undefined {
  if (typeof window === "undefined") {
    return undefined;
  }
  let storageValue: string | null = null;
  try {
    storageValue = window.sessionStorage.getItem("intellitools.sourceWindowHandle");
  } catch {
    storageValue = null;
  }
  const raw = (window as typeof window & { [SOURCE_WINDOW_HANDLE_KEY]?: unknown })[SOURCE_WINDOW_HANDLE_KEY]
    ?? storageValue;
  if (typeof raw === "number") {
    return Number.isFinite(raw) ? raw : undefined;
  }
  if (typeof raw !== "string" || raw.trim().length === 0) {
    return undefined;
  }
  const parsed = Number.parseInt(raw, 10);
  return Number.isFinite(parsed) ? parsed : undefined;
}
