export type EditorTab = "text" | "html" | "qq" | "im";

export type HtmlEditSurface = "rich" | "source";

export function supportsBodyEditing(kind: string): boolean {
  return kind === "TextClipItem" || kind === "HtmlClipItem" || kind === "QQRichTextItem";
}

export function supportsHtmlTabs(kind: string): boolean {
  return kind === "HtmlClipItem";
}

export function supportsQqTab(kind: string): boolean {
  return kind === "QQRichTextItem";
}

export function supportsImTab(kind: string): boolean {
  return kind === "QQRichTextItem";
}

export function fileNameFromPath(path: string): string {
  const i = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return i >= 0 ? path.slice(i + 1) : path;
}

export function filePathsEqual(a: readonly string[], b: readonly string[]): boolean {
  if (a.length !== b.length) {
    return false;
  }
  return a.every((v, i) => v === b[i]);
}

/** Middle ellipsis for long plain text (character-based fallback). */
export function middleEllipsis(text: string, maxLength: number): string {
  const value = text.trim();
  if (maxLength < 10 || value.length <= maxLength) {
    return value;
  }
  const keep = maxLength - 3;
  const head = Math.ceil(keep / 2);
  const tail = Math.floor(keep / 2);
  return `${value.slice(0, head)}...${value.slice(value.length - tail)}`;
}

export type ParsedPathSegments = {
  root: string;
  segments: string[];
  sep: string;
};

/** Split a file path into root prefix + directory/file segments. */
export function parsePathSegments(path: string): ParsedPathSegments {
  const trimmed = path.trim();
  if (!trimmed) {
    return { root: "", segments: [], sep: "\\" };
  }

  const sep = trimmed.includes("\\") ? "\\" : "/";
  let root = "";
  let body = trimmed;

  if (trimmed.startsWith("\\\\")) {
    root = "\\\\";
    body = trimmed.slice(2);
  } else if (/^[A-Za-z]:/.test(trimmed)) {
    root = `${trimmed.slice(0, 2)}${sep}`;
    body = trimmed.slice(3);
  } else if (trimmed.startsWith("/")) {
    root = "/";
    body = trimmed.slice(1);
  }

  const segments = body.split(/[/\\]/u).filter((segment) => segment.length > 0);
  return { root, segments, sep };
}

function assembleEllipsisPath(
  root: string,
  head: string[],
  tail: string[],
  omitted: boolean,
  sep: string
): string {
  const headPart = head.join(sep);
  const tailPart = tail.join(sep);

  if (!omitted) {
    return root + [...head, ...tail].join(sep);
  }

  if (headPart && tailPart) {
    return `${root}${headPart}${sep}...${sep}${tailPart}`;
  }
  if (headPart) {
    return `${root}${headPart}${sep}...`;
  }
  if (tailPart) {
    return root ? `${root}...${sep}${tailPart}` : `...${sep}${tailPart}`;
  }
  return `${root}...`;
}

/**
 * Collapse long paths by omitting whole directory segments (not mid-segment chars).
 * Example: C:\Users\Public\Documents\a\b\c\readme.txt → C:\Users\...\b\c\readme.txt
 */
export function middleEllipsisPath(path: string, maxLength: number): string {
  const trimmed = path.trim();
  if (!trimmed || trimmed.length <= maxLength) {
    return trimmed;
  }

  const { root, segments, sep } = parsePathSegments(trimmed);
  if (segments.length <= 1) {
    return middleEllipsis(trimmed, maxLength);
  }

  let best = "";
  let bestVisible = -1;
  let bestLength = -1;

  for (let tailCount = 1; tailCount <= segments.length; tailCount += 1) {
    const tail = segments.slice(-tailCount);
    const maxHead = segments.length - tailCount;

    for (let headCount = maxHead; headCount >= 0; headCount -= 1) {
      const head = segments.slice(0, headCount);
      const omitted = headCount + tailCount < segments.length;
      const candidate = assembleEllipsisPath(root, head, tail, omitted, sep);
      if (candidate.length > maxLength) {
        continue;
      }

      const visible = headCount + tailCount;
      if (visible > bestVisible || (visible === bestVisible && candidate.length > bestLength)) {
        best = candidate;
        bestVisible = visible;
        bestLength = candidate.length;
      }
    }
  }

  return best || middleEllipsis(trimmed, maxLength);
}
