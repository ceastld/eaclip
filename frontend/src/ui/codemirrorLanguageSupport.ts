import { css } from "@codemirror/lang-css";
import { html } from "@codemirror/lang-html";
import { javascript } from "@codemirror/lang-javascript";
import { json } from "@codemirror/lang-json";
import { StreamLanguage } from "@codemirror/language";
import { csharp } from "@codemirror/legacy-modes/mode/clike";
import type { Extension } from "@codemirror/state";
import type { DetectedEditorLanguage } from "../core/detectEditorLanguageFromText";

export type ClipEditorLanguage = DetectedEditorLanguage;

/** CodeMirror language extensions for clip body syntax modes. */
export function buildLanguageExtension(language: ClipEditorLanguage): Extension {
  switch (language) {
    case "html":
      return html();
    case "css":
      return css();
    case "javascript":
      return javascript();
    case "json":
      return json();
    case "csharp":
      return StreamLanguage.define(csharp);
    case "plaintext":
    default:
      return [];
  }
}
