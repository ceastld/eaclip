/** Helpers for FileMenuConfig.Files: one path/separator per line (`---` = separator). */

const SEPARATOR_LINE = /^-+$/;

export function isFileMenuSeparatorLine(line: string): boolean {
  return SEPARATOR_LINE.test(line.trim());
}

export function parseFileMenuPathLines(text: string | null | undefined): string[] {
  if (!text) {
    return [];
  }
  return text
    .split(/\r\n|\r|\n/)
    .map((l) => l.trim())
    .filter((l) => l.length > 0);
}

export function joinFileMenuPathLines(lines: Iterable<string>): string {
  const out: string[] = [];
  const seen = new Set<string>();
  for (const raw of lines) {
    const trimmed = (raw ?? "").trim().replace(/^"+|"+$/g, "");
    if (!trimmed) {
      continue;
    }
    if (isFileMenuSeparatorLine(trimmed)) {
      out.push("---");
      continue;
    }
    const key = trimmed.toLowerCase();
    if (seen.has(key)) {
      continue;
    }
    seen.add(key);
    out.push(trimmed);
  }
  return out.join("\n");
}

export function folderBasename(path: string): string {
  const trimmed = path.replace(/[\\/]+$/, "");
  const i = Math.max(trimmed.lastIndexOf("\\"), trimmed.lastIndexOf("/"));
  const name = i >= 0 ? trimmed.slice(i + 1) : trimmed;
  return name || path;
}

export function moveFileMenuLine(lines: string[], index: number, delta: number): string[] {
  const target = index + delta;
  if (target < 0 || target >= lines.length || index < 0 || index >= lines.length) {
    return lines;
  }
  const next = [...lines];
  const [row] = next.splice(index, 1);
  if (row === undefined) {
    return lines;
  }
  next.splice(target, 0, row);
  return next;
}

export function pathsEqualIgnoreCase(a: string, b: string): boolean {
  return a.trim().replace(/[\\/]+$/, "").toLowerCase() === b.trim().replace(/[\\/]+$/, "").toLowerCase();
}
