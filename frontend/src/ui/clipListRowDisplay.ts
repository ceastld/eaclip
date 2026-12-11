export function formatNaturalTime(value: string): string {
  const timestamp = Date.parse(value);
  if (!Number.isFinite(timestamp)) {
    return "";
  }

  const now = Date.now();
  const diffMs = now - timestamp;
  const absDiffMs = Math.abs(diffMs);
  const minuteMs = 60 * 1000;
  const hourMs = 60 * minuteMs;
  const dayMs = 24 * hourMs;
  if (absDiffMs < 15 * 1000) {
    return "刚刚";
  }

  const rtf = new Intl.RelativeTimeFormat("zh-CN", { numeric: "auto" });
  if (absDiffMs < hourMs) {
    const minuteRounded = Math.round((timestamp - now) / minuteMs);
    if (minuteRounded === 0) {
      return "刚刚";
    }
    return rtf.format(minuteRounded, "minute");
  }
  if (absDiffMs < dayMs) {
    return rtf.format(Math.round((timestamp - now) / hourMs), "hour");
  }
  if (absDiffMs < 30 * dayMs) {
    return rtf.format(Math.round((timestamp - now) / dayMs), "day");
  }

  const target = new Date(timestamp);
  const current = new Date(now);
  if (target.getFullYear() === current.getFullYear()) {
    return `${target.getMonth() + 1}月${target.getDate()}日`;
  }

  return `${target.getFullYear()}年${target.getMonth() + 1}月${target.getDate()}日`;
}

export function getPathFileName(path: string): string {
  const firstLine = path.split(/\r?\n/)[0]?.trim() ?? "";
  const normalized = firstLine.trim();
  if (!normalized) {
    return "";
  }
  const parts = normalized.split(/[\\/]/);
  return parts[parts.length - 1] || normalized;
}

export function formatListImageMetaLine(
  dim: { w: number; h: number } | undefined,
  sizeBytes: number | null | undefined
): string | undefined {
  if (!dim && (sizeBytes == null || sizeBytes < 0)) {
    return undefined;
  }

  return `${dim ? `${dim.w}×${dim.h}` : ""}${dim && sizeBytes != null ? " · " : ""}${
    sizeBytes != null ? formatFileSize(sizeBytes) : ""
  }`;
}

export function formatFileSize(sizeBytes: number | null | undefined): string {
  if (typeof sizeBytes !== "number" || !Number.isFinite(sizeBytes) || sizeBytes < 0) {
    return "";
  }

  const units = ["B", "KB", "MB", "GB", "TB"];
  let size = sizeBytes;
  let unitIndex = 0;
  while (size >= 1024 && unitIndex < units.length - 1) {
    size /= 1024;
    unitIndex += 1;
  }

  if (unitIndex === 0) {
    return `${Math.round(size)}${units[unitIndex]}`;
  }

  const rounded = Math.round(size * 100) / 100;
  return `${rounded}${units[unitIndex]}`;
}

export function normalizeClipListDisplayText(raw: string): string {
  return raw.replace(/\s+/gu, " ").trim();
}

export type ClipListHighlightRange = { start: number; end: number };

/**
 * Collapse all whitespace (including newlines) and remap UTF-16 highlight ranges.
 * List titles use a 2-line clamp with pre-wrap; preserved newlines push marks below the fold.
 */
export function flattenListHighlightForClamp(
  text: string,
  ranges: readonly ClipListHighlightRange[]
): { text: string; ranges: ClipListHighlightRange[] } {
  if (!text) {
    return { text: "", ranges: [] };
  }

  const indexMap = new Int32Array(text.length + 1);
  let out = "";
  let pendingSpace = false;
  for (let i = 0; i < text.length; i += 1) {
    const ch = text[i]!;
    if (/\s/u.test(ch)) {
      indexMap[i] = out.length;
      pendingSpace = out.length > 0;
      continue;
    }
    if (pendingSpace) {
      out += " ";
      pendingSpace = false;
    }
    indexMap[i] = out.length;
    out += ch;
  }
  indexMap[text.length] = out.length;

  const mapped = ranges
    .map((r) => {
      const start = Math.max(0, Math.min(r.start, text.length));
      const end = Math.max(start, Math.min(r.end, text.length));
      let mappedStart = indexMap[start]!;
      let mappedEnd = indexMap[end]!;
      // If start landed on whitespace, advance to the next kept character.
      if (mappedStart === mappedEnd && start < end) {
        for (let i = start; i < end; i += 1) {
          if (!/\s/u.test(text[i]!)) {
            mappedStart = indexMap[i]!;
            break;
          }
        }
        mappedEnd = Math.max(mappedStart, indexMap[end]!);
      }
      return { start: mappedStart, end: mappedEnd };
    })
    .filter((r) => r.end > r.start);

  return { text: out, ranges: mapped };
}
