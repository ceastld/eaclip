/** First line of primary list text (displayText → title → summary), trimmed. */
export function getSingleLinePathCandidateForListItem(item: {
  kind: string;
  displayText?: string | null;
  title?: string | null;
  summary?: string | null;
}): string {
  if (item.kind === "FileClipItem" || item.kind === "ImageClipItem") {
    return "";
  }
  const raw = (item.displayText || item.title || item.summary || "").trim();
  const line = raw.split(/\r?\n/)[0]?.trim() ?? "";
  return line;
}

/**
 * Conservative heuristic: Windows drive path or UNC, single line, bounded length.
 * Server still validates; this avoids noisy API calls for normal sentences.
 */
export function looksLikeSingleLineProbedLocalPath(line: string): boolean {
  const t = line.trim();
  if (!t || t.length < 3 || t.length > 520) {
    return false;
  }
  if (/[\r\n\u2028\u2029]/.test(t)) {
    return false;
  }
  if (/^[a-zA-Z]:[\\/]/.test(t)) {
    return true;
  }
  if (/^\\\\[^\s\\]+[\\/]/.test(t)) {
    return true;
  }
  return false;
}
