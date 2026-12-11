import domainRules from "../../../host/crates/cliphost-core/data/content-link-domains.json" with { type: "json" };

const knownTlds = new Set(domainRules.tlds);
const ambiguousFileSuffixes = new Set(domainRules.ambiguousFileSuffixes);

export type BareHttpLink = { start: number; end: number; href: string; label: string };

// An address starts at a whole token. In particular, never salvage a domain out
// of an email address, another URL scheme, a filename, or a local path.
function isBareLinkStart(text: string, index: number): boolean {
  return index === 0 || /[\s<>"'`()\[\]{},;!?，。；：？！、（）【】《》〈〉“”‘’]/u.test(text[index - 1]!);
}

export function isContentLinkContextBoundary(character: string): boolean {
  // ASCII URL query punctuation remains inside the candidate; Chinese prose
  // punctuation terminates it. Closing ASCII punctuation is trimmed below.
  return /[\s<>"'`，。；：？！、（）【】《》〈〉“”‘’]/u.test(character);
}

export function isContentLinkBoundary(character: string): boolean {
  return isContentLinkContextBoundary(character) || "()[]{}".includes(character);
}

export function trimContentLinkEnd(text: string, start: number, end: number): number {
  while (end > start && /[.,;:!?]/u.test(text[end - 1]!)) end--;
  return end;
}

function tryBareHttpUrl(raw: string): string | null {
  // Stop early on invalid ASCII host punctuation before searching a long
  // remainder. Non-ASCII labels still go through URL's IDNA validation.
  const authority = /^(?:[A-Za-z0-9.-]|[^\x00-\x7f])+(?::[0-9]+)?(?=[/?#]|$)/u.exec(raw)?.[0];
  if (!authority) return null;
  if (authority.includes("@") || authority.includes("%")) return null;
  const colon = authority.indexOf(":");
  const host = colon < 0 ? authority : authority.slice(0, colon);
  if (colon >= 0) {
    const port = authority.slice(colon + 1);
    if (!/^\d+$/u.test(port) || Number(port) < 1 || Number(port) > 65535) return null;
  }
  const hasWww = /^www\./iu.test(host);
  if (!hasWww) {
    if (!/^[A-Za-z0-9.-]+$/u.test(host) || !host.includes(".")) return null;
  }
  try {
    // Validate the authority before parsing a potentially large query string.
    const parsed = new URL(`https://${authority}`);
    const asciiHost = parsed.hostname.toLowerCase();
    if (asciiHost.length > 253) return null;
    const labels = asciiHost.split(".");
    if (labels.length < (hasWww ? 3 : 2)) return null;
    if (labels.some(label => label.length > 63 || !/^[a-z0-9](?:[a-z0-9-]*[a-z0-9])?$/u.test(label))) return null;
    const tld = labels[labels.length - 1]!;
    if (!knownTlds.has(tld) || (!hasWww && ambiguousFileSuffixes.has(tld))) return null;
    // URL's host parser can canonicalize numeric hosts into IPv4 addresses.
    // The TLD check above rejects these rather than making bare IPs clickable.
    return new URL(`https://${raw}`).href;
  } catch {
    return null;
  }
}

/** Conservative scheme-free web addresses, sharing the native host's TLD data. */
export function collectBareHttpLinks(text: string): BareHttpLink[] {
  const matches: BareHttpLink[] = [];
  let index = 0;
  let tokenEnd = 0;
  let candidateEnd = 0;
  let trimmedCandidateEnd = 0;
  let blockedAt = Number.POSITIVE_INFINITY;
  while (index < text.length) {
    if (isContentLinkContextBoundary(text[index]!)) {
      index++;
      continue;
    }
    if (index >= tokenEnd) {
      tokenEnd = index + 1;
      while (tokenEnd < text.length && !isContentLinkContextBoundary(text[tokenEnd]!)) tokenEnd++;
      const token = text.slice(index, tokenEnd);
      // A backslash anywhere makes this a mixed/local path, including a path
      // suffix after a plausible host. Cache token boundaries for long text.
      if (token.includes("\\")) {
        index = tokenEnd;
        continue;
      }
      const blockedPrefix = /[@/\\%:]/u.exec(token);
      blockedAt = blockedPrefix ? index + blockedPrefix.index + blockedPrefix[0].length : Number.POSITIVE_INFINITY;
    }
    if (index >= blockedAt) {
      index = tokenEnd;
      continue;
    }
    if (!/[A-Za-z0-9]/u.test(text[index]!) || !isBareLinkStart(text, index)) {
      index++;
      continue;
    }
    if (index >= candidateEnd) {
      candidateEnd = index + 1;
      while (candidateEnd < tokenEnd && !isContentLinkBoundary(text[candidateEnd]!)) candidateEnd++;
      trimmedCandidateEnd = trimContentLinkEnd(text, index, candidateEnd);
    }
    const label = text.slice(index, trimmedCandidateEnd);
    const href = tryBareHttpUrl(label);
    if (href) matches.push({ start: index, end: index + label.length, href, label });
    index = href ? candidateEnd : index + 1;
  }
  return matches;
}
