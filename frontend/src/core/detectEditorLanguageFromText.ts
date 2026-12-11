import { useEffect, useRef, useState } from "react";

/** Editor syntax language ids used by clip body auto-highlight. */
export type DetectedEditorLanguage = "html" | "css" | "javascript" | "json" | "csharp" | "plaintext";

/** Manual syntax mode in the clip body editor, or follow auto-detection on open. */
export type ClipBodySyntaxHighlightMode = "auto" | DetectedEditorLanguage;

/** Parse `<select>` value for clip body syntax highlight mode. */
export function parseSyntaxHighlightMode(raw: string): ClipBodySyntaxHighlightMode {
  if (raw === "auto") {
    return "auto";
  }
  if (
    raw === "plaintext"
    || raw === "html"
    || raw === "css"
    || raw === "javascript"
    || raw === "json"
    || raw === "csharp"
  ) {
    return raw;
  }
  return "auto";
}

const DETECT_SAMPLE_CHARS = 8000;
/** Upper bound for a full-document JSON.parse attempt (clipboard payloads stay well below this). */
const JSON_PARSE_MAX_CHARS = 512_000;

function sampleForDetect(text: string): string {
  if (text.length <= DETECT_SAMPLE_CHARS) {
    return text;
  }
  return text.slice(0, DETECT_SAMPLE_CHARS);
}

function tryParseJsonDocument(text: string): boolean {
  const trimmed = text.trim();
  if (!trimmed.startsWith("{") && !trimmed.startsWith("[")) {
    return false;
  }
  if (trimmed.length > JSON_PARSE_MAX_CHARS) {
    return false;
  }
  try {
    JSON.parse(trimmed);
    return true;
  } catch {
    return false;
  }
}

/** Heuristic JSON when parse fails (partial payload, large doc sample, etc.). */
function isLikelyJsonStructure(text: string): boolean {
  const fullTrimmed = text.trim();
  if (!fullTrimmed.startsWith("{") && !fullTrimmed.startsWith("[")) {
    return false;
  }

  const sample = sampleForDetect(text);
  const hasQuotedKeys = /"(?:\\.|[^"\\])*"\s*:/.test(sample);
  if (!hasQuotedKeys) {
    return false;
  }

  // Unquoted JS object literal: { foo: 1 } — not JSON.
  if (/[{,]\s*[A-Za-z_$][\w$]*\s*:/.test(sample) && !/^\s*[\[{]\s*"/.test(fullTrimmed)) {
    return false;
  }

  if (fullTrimmed.endsWith("}") || fullTrimmed.endsWith("]")) {
    return true;
  }

  // Opening brace + multiple quoted keys (incomplete but clearly JSON-shaped).
  const keyCount = (sample.match(/"(?:\\.|[^"\\])*"\s*:/g) ?? []).length;
  return keyCount >= 2;
}

function looksLikeJson(text: string): boolean {
  return tryParseJsonDocument(text) || isLikelyJsonStructure(text);
}

/**
 * Heuristic language guess for clipboard / note text (no extra npm deps).
 * Order: HTML -> JSON -> C# -> CSS -> JavaScript -> plaintext.
 */
export function detectEditorLanguageFromText(text: string): DetectedEditorLanguage {
  const s = sampleForDetect(text);
  if (!s.trim()) {
    return "plaintext";
  }

  // 1) HTML — prefer whole-document / markup signals over accidental `<`.
  if (/\b<!doctype\s+html/i.test(s)) {
    return "html";
  }
  if (/<html[\s>/]/i.test(s)) {
    return "html";
  }
  if (/<\/[a-z][\w-]*\s*>/i.test(s)) {
    return "html";
  }
  const openTags = s.match(/<[a-z][\w-]*(?:\s[\s\S]*?)?>/gi);
  if (openTags && openTags.length >= 2) {
    return "html";
  }
  if (/<[a-z][\w-]*(?:\s[^>]*)?\/>/i.test(s) && /<[a-z][\w-]*(?:\s|>)/i.test(s)) {
    return "html";
  }

  // 2) JSON — before C#/JS so embedded code in string values does not steal the mode.
  if (looksLikeJson(text)) {
    return "json";
  }

  // 3) C# — strong tokens; avoid matching TypeScript `namespace` alone.
  if (/\busing\s+System\s*;/i.test(s)) {
    return "csharp";
  }
  if (/\bnamespace\s+[\w.]+\s*\{/.test(s) && /\b(class|struct|interface|enum)\s+\w+/i.test(s)) {
    return "csharp";
  }
  if (/\bpublic\s+(?:abstract\s+|sealed\s+|partial\s+)*class\s+\w+/i.test(s)) {
    return "csharp";
  }
  if (/\bpublic\s+static\s+void\s+Main\s*\(/i.test(s)) {
    return "csharp";
  }
  if (/\[assembly\s*:/i.test(s)) {
    return "csharp";
  }
  if (/#region\b/i.test(s) && /\bvoid\s+\w+\s*\([^)]*\)\s*\{/.test(s)) {
    return "csharp";
  }
  if (/\binternal\s+(?:static\s+)?(?:partial\s+)?class\s+\w+/i.test(s)) {
    return "csharp";
  }
  if (/\bstring\s*\?/.test(s)) {
    return "csharp";
  }
  if (/\b(?:int|long|bool|byte|char|double|float|decimal|object|void)\s*\?/.test(s)) {
    return "csharp";
  }
  if (
    /\b(?:public|private|protected|internal)\s+(?:(?:static|virtual|override|async|readonly|new|extern|unsafe)\s+)*(?:\w+(?:<[^>]+>)?)\s+\w+\s*\(/.test(
      s
    )
  ) {
    return "csharp";
  }

  // 4) CSS — at-rules or declaration blocks with typical property names; skip if strong JS.
  const jsStrong =
    /\b(import|export)\s+/.test(s) ||
    /\b(require|module\.exports|console\.)\b/.test(s) ||
    /=>\s*\{/.test(s) ||
    /\bfunction\s*\*?\s*\w*\s*\([^)]*\)\s*\{/.test(s);
  if (!jsStrong && /@(media|import|keyframes|charset|supports|layer|font-face|page)\b/i.test(s)) {
    return "css";
  }
  if (!jsStrong) {
    const cssPropLike =
      /\b(margin|padding|display|flex|grid|color|background(?:-color)?|font-size|border|width|height|position|top|left|z-index|opacity|transform|transition|box-shadow|overflow|gap)\s*:/i;
    if (cssPropLike.test(s) && /\{[^}]*:\s*[^};]+;/.test(s)) {
      return "css";
    }
  }

  // 5) JavaScript / TypeScript-ish text.
  if (/\bimport\s+[\w*{}\s,]+\s+from\s+['"]/.test(s)) {
    return "javascript";
  }
  if (/\bexport\s+(default\s+)?(async\s+)?(function|class|const|let|var)\b/.test(s)) {
    return "javascript";
  }
  if (/\brequire\s*\(\s*['"]/.test(s)) {
    return "javascript";
  }
  if (/\bmodule\.exports\b/.test(s)) {
    return "javascript";
  }
  if (/\bconsole\.(log|warn|error|debug|info)\s*\(/.test(s)) {
    return "javascript";
  }
  if (/=>/.test(s) && /[{([]]/.test(s)) {
    return "javascript";
  }
  if (/\basync\s+function\s+\w+\s*\(/.test(s)) {
    return "javascript";
  }
  if (/\bclass\s+\w+\s*(extends\s+[\w.]+\s*)?\{/.test(s)) {
    return "javascript";
  }
  if (/\b(function\s+\w+\s*\(|function\s*\()/.test(s) && /\{/.test(s)) {
    return "javascript";
  }

  return "plaintext";
}

/**
 * Run language detection once per clip item when the editor surface is ready (`ready` true).
 * Does not re-run while typing on the same item.
 */
export function useBodyEditorLanguageOnOpen(
  text: string,
  itemId: string,
  ready: boolean
): DetectedEditorLanguage {
  const [language, setLanguage] = useState<DetectedEditorLanguage>("plaintext");
  const detectedForItemIdRef = useRef<string | null>(null);

  useEffect(() => {
    detectedForItemIdRef.current = null;
  }, [itemId]);

  useEffect(() => {
    if (!ready) {
      return;
    }
    if (!text.trim()) {
      return;
    }
    if (detectedForItemIdRef.current === itemId) {
      return;
    }
    detectedForItemIdRef.current = itemId;
    setLanguage(detectEditorLanguageFromText(text));
  }, [ready, itemId, text]);

  return language;
}
