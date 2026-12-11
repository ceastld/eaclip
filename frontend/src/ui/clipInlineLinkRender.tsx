import { type MouseEvent, type ReactNode } from "react";
import type { ClipHighlightHitRange } from "../core/apiClient";
import { collectContentHttpLinks } from "../core/contentHttpLinks";
import { renderTextWithInlineColorSwatches } from "../core/colorInlineTokens";
import { ClipListItemFaIcon, faLightFolder, faLightLink } from "./clipListItemFaIcons";

/** Strip trailing punctuation often pasted after URLs in prose; keeps parsed href safe. */
function trimUrlForOpen(raw: string): string {
  return raw.replace(/[.,;:!?)\]\}>]+$/u, "");
}

function trySafeFileUrlToPath(raw: string): string | null {
  const trimmed = trimUrlForOpen(raw);
  try {
    const u = new URL(trimmed);
    if (u.protocol !== "file:") {
      return null;
    }
    let pathname = decodeURIComponent(u.pathname.replace(/\+/g, "%20"));
    if (/^\/[a-zA-Z]:\//.test(pathname)) {
      return pathname.slice(1).replace(/\//g, "\\");
    }
    if (u.hostname.length > 0) {
      return `\\\\${u.hostname}${pathname.replace(/\//g, "\\")}`;
    }
    return null;
  } catch {
    return null;
  }
}

function tryNormalizeWindowsPathFromMatch(raw: string): string | null {
  const t = trimUrlForOpen(raw).replace(/\//g, "\\");
  if (t.length < 3) {
    return null;
  }
  const drive = /^[a-zA-Z]:\\/.test(t);
  const unc = /^\\\\[^\\]+\\[^\\]+/.test(t);
  if (!drive && !unc) {
    return null;
  }
  if (/[\u0000-\u001f<>:"|?*]/.test(drive ? t.slice(3) : t.slice(2))) {
    return null;
  }
  return t;
}

function isWindowsPathLineBreakChar(ch: string): boolean {
  return ch === "\n" || ch === "\r" || ch === "\u2028" || ch === "\u2029";
}

function isWindowsPathIllegalChar(ch: string): boolean {
  if (isWindowsPathLineBreakChar(ch)) {
    return true;
  }
  const c = ch.charCodeAt(0);
  return c < 32 || '<>:"|?*'.includes(ch);
}

function extendWindowsDriveLetterPath(part: string, letterIndex: number): { raw: string; endExclusive: number } | null {
  if (letterIndex + 2 >= part.length) {
    return null;
  }
  const letter = part[letterIndex]!;
  if (!/[a-zA-Z]/.test(letter) || part[letterIndex + 1] !== ":") {
    return null;
  }
  const sep = part[letterIndex + 2];
  if (sep !== "\\" && sep !== "/") {
    return null;
  }
  let i = letterIndex + 3;
  let acc = `${letter.toUpperCase()}:\\`;
  while (i < part.length) {
    const ch = part[i]!;
    if (isWindowsPathIllegalChar(ch)) {
      break;
    }
    if (ch === "\\" || ch === "/") {
      acc += "\\";
      i++;
      while (i < part.length && (part[i] === "\\" || part[i] === "/")) {
        i++;
      }
      continue;
    }
    acc += ch;
    i++;
  }
  acc = acc.replace(/\\+$/, "");
  if (!/^[a-zA-Z]:\\/.test(acc)) {
    return null;
  }
  const raw = trimUrlForOpen(acc);
  return { raw, endExclusive: i };
}

function extendUncWindowsPath(part: string, i0: number): { raw: string; endExclusive: number } | null {
  if (!part.startsWith("\\\\", i0)) {
    return null;
  }
  let i = i0 + 2;
  if (i >= part.length || isWindowsPathIllegalChar(part[i]!)) {
    return null;
  }
  while (i < part.length) {
    const ch = part[i]!;
    if (ch === "\\" || ch === "/") {
      break;
    }
    if (isWindowsPathIllegalChar(ch)) {
      return null;
    }
    i++;
  }
  if (i >= part.length || (part[i] !== "\\" && part[i] !== "/")) {
    return null;
  }
  i++;
  while (i < part.length && (part[i] === "\\" || part[i] === "/")) {
    i++;
  }
  const shareStart = i;
  if (shareStart >= part.length || isWindowsPathIllegalChar(part[shareStart]!)) {
    return null;
  }
  while (i < part.length) {
    const ch = part[i]!;
    if (ch === "\\" || ch === "/") {
      break;
    }
    if (isWindowsPathIllegalChar(ch)) {
      break;
    }
    i++;
  }
  if (i === shareStart) {
    return null;
  }
  let endExclusive = i;
  while (i < part.length) {
    if (part[i] !== "\\" && part[i] !== "/") {
      break;
    }
    i++;
    while (i < part.length && (part[i] === "\\" || part[i] === "/")) {
      i++;
    }
    const segStart = i;
    if (segStart >= part.length) {
      endExclusive = i;
      break;
    }
    let j = segStart;
    while (j < part.length) {
      const ch = part[j]!;
      if (ch === "\\" || ch === "/") {
        break;
      }
      if (isWindowsPathIllegalChar(ch)) {
        endExclusive = j;
        return { raw: trimUrlForOpen(part.slice(i0, endExclusive).replace(/\//g, "\\")), endExclusive };
      }
      j++;
    }
    if (j === segStart) {
      endExclusive = segStart;
      break;
    }
    endExclusive = j;
    i = j;
  }
  return { raw: trimUrlForOpen(part.slice(i0, endExclusive).replace(/\//g, "\\")), endExclusive };
}

type CollectedInlineLink =
  | { start: number; end: number; kind: "http"; href: string; label: string }
  | { start: number; end: number; kind: "path"; path: string; label: string };

function collectPathMatchesInLine(part: string, lineStartOffset: number): CollectedInlineLink[] {
  const candidates: CollectedInlineLink[] = [];
  const fileUrlRe = /file:\/\/[^\s<>"']+/gi;
  for (const m of part.matchAll(fileUrlRe)) {
    const p = trySafeFileUrlToPath(m[0]);
    if (p) {
      const start = (m.index ?? 0) + lineStartOffset;
      const end = start + m[0].length;
      candidates.push({
        start,
        end,
        kind: "path",
        path: p,
        label: m[0]
      });
    }
  }
  const driveHeadRe = /(?<![A-Za-z0-9])[a-zA-Z]:[\\/]/g;
  let dm: RegExpExecArray | null;
  while ((dm = driveHeadRe.exec(part)) !== null) {
    const idx = dm.index;
    const ext = extendWindowsDriveLetterPath(part, idx);
    if (!ext) {
      continue;
    }
    const p = tryNormalizeWindowsPathFromMatch(ext.raw);
    if (p) {
      const start = idx + lineStartOffset;
      const end = ext.endExclusive + lineStartOffset;
      candidates.push({
        start,
        end,
        kind: "path",
        path: p,
        label: part.slice(idx, ext.endExclusive)
      });
    }
  }
  let uncScan = 0;
  while (uncScan < part.length) {
    const hit = part.indexOf("\\\\", uncScan);
    if (hit < 0) {
      break;
    }
    const ext = extendUncWindowsPath(part, hit);
    if (ext) {
      const p = tryNormalizeWindowsPathFromMatch(ext.raw);
      if (p) {
        const start = hit + lineStartOffset;
        const end = ext.endExclusive + lineStartOffset;
        candidates.push({
          start,
          end,
          kind: "path",
          path: p,
          label: part.slice(hit, ext.endExclusive)
        });
        uncScan = ext.endExclusive;
        continue;
      }
    }
    uncScan = hit + 1;
  }
  candidates.sort((a, b) => a.start - b.start || b.end - b.start - (a.end - a.start));
  const merged: CollectedInlineLink[] = [];
  for (const c of candidates) {
    if (merged.some((x) => c.start < x.end && c.end > x.start)) {
      continue;
    }
    merged.push(c);
  }
  merged.sort((a, b) => a.start - b.start);
  return merged;
}

function collectInlineLinkMatchesInLine(part: string, lineStartOffset: number): CollectedInlineLink[] {
  const parsed = collectContentHttpLinks(part);
  const candidates: CollectedInlineLink[] = parsed.links.map(link => ({
    ...link, kind: "http", start: link.start + lineStartOffset, end: link.end + lineStartOffset
  }));
  for (const range of parsed.ordinaryRanges) {
    candidates.push(...collectPathMatchesInLine(part.slice(range.start, range.end), range.start + lineStartOffset));
  }
  candidates.sort((left, right) => left.start - right.start || right.end - left.end);
  const merged: CollectedInlineLink[] = [];
  for (const candidate of candidates) {
    if (merged.length === 0 || candidate.start >= merged[merged.length - 1]!.end) merged.push(candidate);
  }
  return merged;
}

function collectInlineLinkMatches(part: string): CollectedInlineLink[] {
  const all: CollectedInlineLink[] = [];
  let lineStart = 0;
  for (let i = 0; i < part.length; i++) {
    const ch = part[i]!;
    if (!isWindowsPathLineBreakChar(ch)) {
      continue;
    }
    if (i > lineStart) {
      all.push(...collectInlineLinkMatchesInLine(part.slice(lineStart, i), lineStart));
    }
    if (ch === "\r" && part[i + 1] === "\n") {
      i++;
    }
    lineStart = i + 1;
  }
  if (lineStart < part.length) {
    all.push(...collectInlineLinkMatchesInLine(part.slice(lineStart), lineStart));
  }
  all.sort((a, b) => a.start - b.start || b.end - b.start - (a.end - a.start));
  const merged: CollectedInlineLink[] = [];
  for (const c of all) {
    if (merged.some((x) => c.start < x.end && c.end > x.start)) {
      continue;
    }
    merged.push(c);
  }
  return merged;
}

/** Use the list's existing URL highlighting rules for static preview categories. */
export function hasInlineHttpLink(text: string): boolean {
  return collectInlineLinkMatches(text).some((match) => match.kind === "http");
}

function buildInHitFlagsFromRanges(
  length: number,
  ranges: readonly ClipHighlightHitRange[] | undefined
): boolean[] {
  const flags = new Array<boolean>(length).fill(false);
  if (!ranges || ranges.length === 0) {
    return flags;
  }
  for (const r of ranges) {
    if (typeof r.start !== "number" || typeof r.end !== "number") {
      continue;
    }
    const s = Math.max(0, Math.min(length, Math.floor(r.start)));
    const e = Math.max(s, Math.min(length, Math.floor(r.end)));
    for (let i = s; i < e; i++) {
      flags[i] = true;
    }
  }
  return flags;
}

function hitAwareSwatchChunks(
  scan: string,
  inHit: boolean[],
  start: number,
  end: number,
  keyPrefix: string
): JSX.Element[] {
  if (start >= end) {
    return [];
  }
  const out: JSX.Element[] = [];
  let i = start;
  let sub = 0;
  while (i < end) {
    const h = inHit[i] ?? false;
    let j = i + 1;
    while (j < end && (inHit[j] ?? false) === h) {
      j += 1;
    }
    const slice = scan.slice(i, j);
    const ck = `${keyPrefix}_hw_${sub}`;
    sub += 1;
    if (h) {
      out.push(
        <mark key={ck} className="item-hit">
          {renderTextWithInlineColorSwatches(slice, `${ck}_mk`)}
        </mark>
      );
    } else {
      out.push(
        <span key={ck}>{renderTextWithInlineColorSwatches(slice, `${ck}_sp`)}</span>
      );
    }
    i = j;
  }
  return out;
}

type ClipInlineLinkSegmentProps = {
  kind: "http" | "path";
  title: string;
  openAriaLabel: string;
  onOpen: () => void;
  children: ReactNode;
};

function ClipInlineLinkSegment({
  kind,
  title,
  openAriaLabel,
  onOpen,
  children
}: ClipInlineLinkSegmentProps): JSX.Element {
  const textClass = kind === "http" ? "item-text-url" : "item-text-path";

  const handleOpenClick = (event: MouseEvent<HTMLButtonElement>): void => {
    event.stopPropagation();
    onOpen();
  };

  return (
    <span className="item-inline-link" title={title}>
      <span className={textClass}>{children}</span>
      <button
        type="button"
        className="item-inline-open-btn"
        aria-label={openAriaLabel}
        title={openAriaLabel}
        onClick={handleOpenClick}
      >
        <ClipListItemFaIcon
          glyph={kind === "http" ? faLightLink : faLightFolder}
          className="item-inline-open-icon"
        />
        <span className="item-inline-open-label">打开</span>
      </button>
    </span>
  );
}

function renderScanWithLinksAndHits(
  scan: string,
  inHit: boolean[],
  onOpenShellPath: ((path: string) => void) | undefined,
  keyBase: string
): JSX.Element[] {
  const matches = collectInlineLinkMatches(scan);
  if (matches.length === 0) {
    return hitAwareSwatchChunks(scan, inHit, 0, scan.length, `${keyBase}_plain`);
  }
  const out: JSX.Element[] = [];
  let last = 0;
  let mi = 0;
  for (const m of matches) {
    if (m.start > last) {
      out.push(...hitAwareSwatchChunks(scan, inHit, last, m.start, `${keyBase}_gap_${mi}`));
    }
    const inner = hitAwareSwatchChunks(scan, inHit, m.start, m.end, `${keyBase}_in_${mi}`);
    if (m.kind === "http") {
      const uk = `${keyBase}_url_${mi}`;
      out.push(
        <ClipInlineLinkSegment
          key={uk}
          kind="http"
          title={m.href}
          openAriaLabel="在浏览器中打开链接"
          onOpen={() => {
            window.open(m.href, "_blank", "noopener,noreferrer");
          }}
        >
          {inner}
        </ClipInlineLinkSegment>
      );
    } else if (onOpenShellPath) {
      const fk = `${keyBase}_path_${mi}`;
      out.push(
        <ClipInlineLinkSegment
          key={fk}
          kind="path"
          title={m.path}
          openAriaLabel="在资源管理器或默认应用中打开"
          onOpen={() => onOpenShellPath(m.path)}
        >
          {inner}
        </ClipInlineLinkSegment>
      );
    } else {
      out.push(...inner);
    }
    last = m.end;
    mi += 1;
  }
  if (last < scan.length) {
    out.push(...hitAwareSwatchChunks(scan, inHit, last, scan.length, `${keyBase}_tail_${mi}`));
  }
  return out;
}

/**
 * Renders list title with search hits and inline links.
 * `highlightHitRanges` are UTF-16 indices into `text` (same as `highlightedText` from API); `end` is exclusive.
 */
export function renderHighlightedTextWithLinks(
  text: string,
  onOpenShellPath?: (path: string) => void,
  highlightHitRanges?: readonly ClipHighlightHitRange[]
): JSX.Element[] {
  if (!text) {
    return [];
  }
  const inHit = buildInHitFlagsFromRanges(text.length, highlightHitRanges);
  return renderScanWithLinksAndHits(text, inHit, onOpenShellPath, "hlw");
}
