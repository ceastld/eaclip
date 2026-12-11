/** Split persisted process list (matches server `ProcessHelper.SplitNames` separators). */
export function splitSettingsProcessNames(value: string): string[] {
  return value
    .split(/[,，;；]/)
    .map((part) => normalizeSettingsProcessToken(part))
    .filter(Boolean);
}

/** Persist as semicolon-separated tokens without `.exe` (matches `Process.ProcessName`). */
export function joinSettingsProcessNames(tokens: readonly string[]): string {
  const seen = new Set<string>();
  const ordered: string[] = [];
  for (const raw of tokens) {
    const token = normalizeSettingsProcessToken(raw);
    if (!token || seen.has(token)) {
      continue;
    }
    seen.add(token);
    ordered.push(token);
  }
  return ordered.join(";");
}

export function normalizeSettingsProcessToken(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) {
    return "";
  }
  const lower = trimmed.toLowerCase();
  return lower.endsWith(".exe") ? lower.slice(0, -4) : lower;
}

export function displaySettingsProcessToken(token: string): string {
  const norm = normalizeSettingsProcessToken(token);
  return norm || token.trim();
}
