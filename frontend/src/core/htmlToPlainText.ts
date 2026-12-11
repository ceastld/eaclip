/**
 * Best-effort plain text from an HTML fragment (e.g. Quill / editor output).
 * Used to keep clip `bodyText` aligned with `htmlData` on save.
 *
 * Preserves structure where possible: block elements and <br> become newlines,
 * table cells are separated by tabs, <pre> keeps internal whitespace,
 * and leading spaces/tabs at the start of each output line are kept when not inside <pre>.
 */

import { clipboardHtmlEditorValue } from "./clipboardHtmlEditor";

const SKIP_TAGS = new Set([
  "SCRIPT",
  "STYLE",
  "TEMPLATE",
  "NOSCRIPT",
  "SVG",
  "IFRAME",
  "OBJECT",
  "CANVAS",
  "VIDEO",
  "AUDIO"
]);

/** Elements that imply a line break after their subtree (HTML block-level + table rows). */
const BLOCK_TAGS = new Set([
  "ADDRESS",
  "ARTICLE",
  "ASIDE",
  "BLOCKQUOTE",
  "CENTER",
  "DD",
  "DETAILS",
  "DIALOG",
  "DIV",
  "DL",
  "DT",
  "FIELDSET",
  "FIGCAPTION",
  "FIGURE",
  "FOOTER",
  "FORM",
  "H1",
  "H2",
  "H3",
  "H4",
  "H5",
  "H6",
  "HEADER",
  "LI",
  "MAIN",
  "MENU",
  "NAV",
  "OL",
  "P",
  "PRE",
  "SECTION",
  "SUMMARY",
  "TABLE",
  "TR",
  "UL"
]);

type WalkCtx = {
  inPre: boolean;
};

type Accum = {
  parts: string[];
  /** True if the joined tail currently ends with a newline. */
  tailNl: boolean;
};

function createAccum(): Accum {
  return { parts: [], tailNl: false };
}

/**
 * Collapse horizontal whitespace inside a line but keep leading spaces/tabs on each line.
 */
function normalizeLineWhitespacePreservingLead(line: string): string {
  const m = /^([ \t]*)([\s\S]*)$/.exec(line);
  if (!m) {
    return line;
  }
  const lead = m[1];
  const rest = m[2].replace(/[ \t\f\v]+/g, " ").trimEnd();
  return lead + rest;
}

/** Normalize line breaks and horizontal space outside of <pre>, preserving indentation at line starts. */
function normalizeNonPrePlainText(text: string): string {
  let t = text.replace(/\u00a0/g, " ");
  t = t.replace(/\r\n/g, "\n").replace(/\r/g, "\n");
  return t
    .split("\n")
    .map((line) => normalizeLineWhitespacePreservingLead(line))
    .join("\n");
}

function appendRaw(a: Accum, chunk: string): void {
  if (!chunk) {
    return;
  }
  a.parts.push(chunk);
  a.tailNl = chunk.endsWith("\n");
}

function appendNormalizedText(a: Accum, text: string, inPre: boolean): void {
  if (!text) {
    return;
  }
  if (inPre) {
    appendRaw(a, text.replace(/\u00a0/g, " "));
    return;
  }
  appendRaw(a, normalizeNonPrePlainText(text));
}

function appendBlockEndNewline(a: Accum): void {
  if (a.parts.length === 0) {
    return;
  }
  if (!a.tailNl) {
    a.parts.push("\n");
    a.tailNl = true;
  }
}

function isBlockTag(tag: string): boolean {
  return BLOCK_TAGS.has(tag);
}

function walkNode(node: Node, a: Accum, ctx: WalkCtx): void {
  if (node.nodeType === Node.TEXT_NODE) {
    appendNormalizedText(a, node.nodeValue ?? "", ctx.inPre);
    return;
  }

  if (node.nodeType === Node.COMMENT_NODE) {
    return;
  }

  if (node.nodeType !== Node.ELEMENT_NODE) {
    return;
  }

  const el = node as Element;
  const tag = el.tagName;

  if (SKIP_TAGS.has(tag)) {
    return;
  }

  if (tag === "BR") {
    appendRaw(a, "\n");
    return;
  }

  if (tag === "WBR") {
    return;
  }

  if (tag === "HR") {
    appendBlockEndNewline(a);
    appendRaw(a, "---\n");
    return;
  }

  if (tag === "IMG" || tag === "AREA") {
    const alt = el.getAttribute("alt")?.trim();
    if (alt) {
      appendNormalizedText(a, `[${alt}]`, false);
    }
    return;
  }

  if (tag === "TD" || tag === "TH") {
    const prev = el.previousElementSibling;
    if (prev && (prev.tagName === "TD" || prev.tagName === "TH")) {
      appendRaw(a, "\t");
    }
  }

  const wasPre = ctx.inPre;
  if (tag === "PRE") {
    ctx.inPre = true;
  }

  const block = isBlockTag(tag);
  for (const child of Array.from(el.childNodes)) {
    walkNode(child, a, ctx);
  }

  if (tag === "PRE") {
    ctx.inPre = wasPre;
  }

  if (block) {
    appendBlockEndNewline(a);
  }
}

function normalizeOutput(raw: string): string {
  return raw
    .replace(/\r\n/g, "\n")
    .replace(/\r/g, "\n")
    .replace(/\n{3,}/g, "\n\n")
    .replace(/[ \t]+\n/g, "\n")
    .trimEnd();
}

function domWalkToPlainText(body: HTMLElement): string {
  const a = createAccum();
  const ctx: WalkCtx = { inPre: false };
  for (const child of Array.from(body.childNodes)) {
    walkNode(child, a, ctx);
  }
  return normalizeOutput(a.parts.join(""));
}

/**
 * Regex fallback when DOMParser is unavailable (e.g. some SSR). Less accurate
 * but still maps common break tags to newlines before tag stripping.
 */
function fallbackPlainText(html: string): string {
  let s = html
    .replace(/<script\b[\s\S]*?<\/script>/gi, "")
    .replace(/<style\b[\s\S]*?<\/style>/gi, "")
    .replace(/<noscript\b[\s\S]*?<\/noscript>/gi, "");

  s = s
    .replace(/<br\s*\/?>/gi, "\n")
    .replace(/<hr\s*\/?>/gi, "\n---\n")
    .replace(
      /<\/(p|div|address|article|aside|blockquote|center|dd|details|dt|fieldset|figcaption|figure|footer|form|h[1-6]|header|li|main|nav|pre|section|summary|table|tr|ul|ol)\s*>/gi,
      "\n"
    );

  s = s.replace(/<[^>]+>/g, " ");
  s = s.replace(/\u00a0/g, " ");

  const lines = s.split("\n").map((line) => normalizeLineWhitespacePreservingLead(line));
  return normalizeOutput(lines.join("\n"));
}

export function htmlToPlainText(html: string): string {
  const trimmed = clipboardHtmlEditorValue(html ?? "").trim();
  if (!trimmed) {
    return "";
  }
  if (typeof DOMParser === "undefined") {
    return fallbackPlainText(trimmed);
  }
  try {
    const doc = new DOMParser().parseFromString(trimmed, "text/html");
    const body = doc.body;
    if (!body) {
      return fallbackPlainText(trimmed);
    }
    return domWalkToPlainText(body);
  } catch {
    return fallbackPlainText(trimmed);
  }
}
