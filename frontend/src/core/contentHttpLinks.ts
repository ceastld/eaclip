import { collectBareHttpLinks, isContentLinkBoundary, isContentLinkContextBoundary, trimContentLinkEnd, type BareHttpLink } from "./bareHttpLinks";

export type ContentTextRange = { start: number; end: number };
type MarkdownLinkRange = ContentTextRange & { destination: ContentTextRange };
type MarkdownParseResult = { link?: MarkdownLinkRange; scannedEnd: number };

function isLineBreak(character: string): boolean {
  return /[\r\n\u2028\u2029]/u.test(character);
}

function skipWhitespace(text: string, index: number): number {
  while (index < text.length && /\s/u.test(text[index]!) && !isLineBreak(text[index]!)) index++;
  return index;
}

function parseMarkdownLink(text: string, labelStart: number, labelEnd: number): MarkdownParseResult {
  let index = skipWhitespace(text, labelEnd + 2);
  let destinationStart = index;
  let destinationEnd = index;
  if (text[index] === "<") {
    destinationStart = ++index;
    while (index < text.length && text[index] !== ">" && !isLineBreak(text[index]!)) {
      if (text[index] === "<") return { scannedEnd: index };
      index += text[index] === "\\" && index + 1 < text.length ? 2 : 1;
    }
    if (text[index] !== ">") return { scannedEnd: index };
    destinationEnd = index++;
  } else {
    let depth = 0;
    while (index < text.length && !isLineBreak(text[index]!)) {
      const character = text[index]!;
      if (character === "\\" && index + 1 < text.length) { index += 2; continue; }
      if (/\s/u.test(character)) break;
      if (character === "(") depth++;
      if (character === ")") {
        if (depth === 0) break;
        depth--;
      }
      index++;
    }
    if (depth !== 0) return { scannedEnd: index };
    destinationEnd = index;
  }
  const beforeWhitespace = index;
  index = skipWhitespace(text, index);
  if (text[index] !== ")") {
    if (index === beforeWhitespace || !["\"", "'", "("].includes(text[index] ?? "")) return { scannedEnd: index };
    const opener = text[index++]!;
    const closer = opener === "(" ? ")" : opener;
    let depth = 1;
    while (index < text.length && !isLineBreak(text[index]!)) {
      const character = text[index++]!;
      if (character === "\\" && index < text.length) { index++; continue; }
      if (opener === "(" && character === "(") return { scannedEnd: index };
      if (character === closer && --depth === 0) break;
    }
    if (depth !== 0) return { scannedEnd: index };
    index = skipWhitespace(text, index);
    if (text[index] !== ")") return { scannedEnd: index };
  }
  return {
    link: { start: labelStart, end: index + 1,
      destination: { start: destinationStart, end: destinationEnd } },
    scannedEnd: index + 1
  };
}

function markdownLinks(text: string): MarkdownLinkRange[] {
  const stack: number[] = [];
  const labels: { start: number; end: number }[] = [];
  for (let index = 0; index < text.length; index++) {
    const character = text[index]!;
    if (character === "\\") { index++; continue; }
    if (isLineBreak(character)) { stack.length = 0; continue; }
    if (character === "[") stack.push(index);
    else if (character === "]" && stack.length > 0) {
      const start = stack.pop()!;
      if (text[index + 1] === "(") labels.push({ start, end: index });
    }
  }
  labels.sort((left, right) => left.start - right.start);
  const links: MarkdownLinkRange[] = [];
  let skipThrough = 0;
  let contextCursor = 0;
  let blockedPrefix = false;
  for (const label of labels) {
    if (label.start < skipThrough) continue;
    while (contextCursor < label.start) {
      const character = text[contextCursor++]!;
      if (isContentLinkContextBoundary(character)) blockedPrefix = false;
      else if ("@/\\%:".includes(character)) blockedPrefix = true;
    }
    // A path, email or scheme prefix also makes apparent Markdown structural
    // brackets ordinary text, preserving URLs such as https://[::1](note).
    if (blockedPrefix) continue;
    const parsed = parseMarkdownLink(text, label.start, label.end);
    skipThrough = parsed.link?.end ?? Math.max(label.end + 2, parsed.scannedEnd);
    if (parsed.link) {
      links.push(parsed.link);
      contextCursor = parsed.link.end;
      blockedPrefix = false;
    }
  }
  return links;
}

function emphasisRanges(text: string, start: number, end: number): ContentTextRange[] {
  const openers = new Map<string, number>();
  const ranges: ContentTextRange[] = [];
  let tokenEnd = start;
  let blockedAt = Number.POSITIVE_INFINITY;
  let tokenBackslash = false;
  const openBoundary = (index: number): boolean => index === start || /[\s<>"'`()\[\]{},;!?，。；：？！、（）【】《》〈〉“”‘’]/u.test(text[index - 1]!);
  const closeBoundary = (index: number): boolean => index === end || /[\s<>"'`()\[\]{},.;:!?，。；：？！、（）【】《》〈〉“”‘’]/u.test(text[index]!);
  for (let index = start; index + 1 < end; index++) {
    if (isContentLinkContextBoundary(text[index]!)) continue;
    if (index >= tokenEnd) {
      tokenEnd = index + 1;
      while (tokenEnd < end && !isContentLinkContextBoundary(text[tokenEnd]!)) tokenEnd++;
      const token = text.slice(index, tokenEnd);
      const blocker = /[@/\\%:]/u.exec(token);
      blockedAt = blocker ? index + blocker.index : Number.POSITIVE_INFINITY;
      tokenBackslash = token.includes("\\");
    }
    const marker = text.slice(index, index + 2);
    if (marker !== "**" && marker !== "__" && marker !== "~~") continue;
    const opener = openers.get(marker);
    if (opener !== undefined && index > opener + 2 && !/\s/u.test(text[index - 1]!) && closeBoundary(index + 2)) {
      ranges.push({ start: opener, end: opener + 2 }, { start: index, end: index + 2 });
      openers.delete(marker);
    } else if (!tokenBackslash && index < blockedAt && openBoundary(index) && index + 2 < end && !/\s/u.test(text[index + 2]!)) {
      openers.set(marker, index);
    }
    index++;
  }
  return ranges.sort((left, right) => left.start - right.start);
}

function httpCandidateEnd(text: string, start: number, schemeEnd: number): number {
  let index = schemeEnd;
  let authority = true;
  let ipv6 = false;
  while (index < text.length) {
    const character = text[index]!;
    if (character === "[" && authority && (index === schemeEnd || text[index - 1] === "@")) ipv6 = true;
    else if (character === "]" && ipv6) ipv6 = false;
    else if (isContentLinkBoundary(character)) break;
    if (!ipv6 && "/?#".includes(character)) authority = false;
    index++;
  }
  return trimContentLinkEnd(text, start, index);
}

function scanHttpLinks(text: string, offset: number): BareHttpLink[] {
  const links: BareHttpLink[] = [];
  const heads = /https?:\/\//gi;
  let match: RegExpExecArray | null;
  while ((match = heads.exec(text)) !== null) {
    const start = match.index!;
    const end = httpCandidateEnd(text, start, start + match[0].length);
    const label = text.slice(start, end);
    heads.lastIndex = Math.max(heads.lastIndex, end);
    try {
      const parsed = new URL(label);
      if (parsed.protocol === "http:" || parsed.protocol === "https:") {
        links.push({ start: start + offset, end: end + offset, href: parsed.href, label });
      }
    } catch { /* Invalid candidate remains ordinary text. */ }
  }
  links.push(...collectBareHttpLinks(text).map(link => ({ ...link, start: link.start + offset, end: link.end + offset })));
  links.sort((left, right) => left.start - right.start || right.end - left.end);
  const merged: BareHttpLink[] = [];
  for (const link of links) {
    if (merged.length === 0 || link.start >= merged[merged.length - 1]!.end) merged.push(link);
  }
  return merged;
}

function permitsBareMarkdownSuffix(text: string, syntax: MarkdownLinkRange, nextSyntaxStart: number): boolean {
  // An immediately trailing backslash makes this part of a local path. The
  // next complete Markdown link is a separate semantic context of its own.
  let suffixEnd = syntax.end;
  while (suffixEnd < nextSyntaxStart && !isContentLinkContextBoundary(text[suffixEnd]!)) suffixEnd++;
  return !text.slice(syntax.end, suffixEnd).includes("\\");
}

/** Extract visible URL slices without rendering or rewriting Markdown text. */
export function collectContentHttpLinks(text: string): {
  links: BareHttpLink[]; markdownRanges: ContentTextRange[]; ordinaryRanges: ContentTextRange[]
} {
  const markdown = markdownLinks(text);
  const ordinaryRanges: ContentTextRange[] = [];
  const links: BareHttpLink[] = [];
  const scanOrdinary = (start: number, end: number): void => {
    let cursor = start;
    for (const marker of emphasisRanges(text, start, end)) {
      if (cursor < marker.start) ordinaryRanges.push({ start: cursor, end: marker.start });
      cursor = marker.end;
    }
    if (cursor < end) ordinaryRanges.push({ start: cursor, end });
  };
  let cursor = 0;
  for (let index = 0; index < markdown.length; index++) {
    const syntax = markdown[index]!;
    scanOrdinary(cursor, syntax.start);
    const destination = text.slice(syntax.destination.start, syntax.destination.end);
    const target = scanHttpLinks(destination, 0).find(link => link.start === 0);
    const explicitHttp = /^https?:\/\//i.test(destination);
    if (target && (explicitHttp || permitsBareMarkdownSuffix(text, syntax, markdown[index + 1]?.start ?? text.length))) {
      links.push({ ...target, start: target.start + syntax.destination.start, end: target.end + syntax.destination.start });
    }
    cursor = syntax.end;
  }
  scanOrdinary(cursor, text.length);
  for (const range of ordinaryRanges) links.push(...scanHttpLinks(text.slice(range.start, range.end), range.start));
  links.sort((left, right) => left.start - right.start || right.end - left.end);
  return { links, markdownRanges: markdown.map(({ start, end }) => ({ start, end })), ordinaryRanges };
}
