import { EditorView } from "@codemirror/view";
import type { Extension } from "@codemirror/state";
import { CeaClipThemeChangeEvent } from "../core/clipThemePalette";
import {
  CeaWindowBackgroundImageChangeEvent,
  WINDOW_BACKGROUND_IMAGE_ROOT_CLASS
} from "../core/clipWindowBackgroundImage";

function readCssVar(name: string, root: HTMLElement = document.documentElement): string {
  return getComputedStyle(root).getPropertyValue(name).trim();
}

export function hasWindowBackgroundImage(root: HTMLElement = document.documentElement): boolean {
  return root.classList.contains(WINDOW_BACKGROUND_IMAGE_ROOT_CLASS);
}

function resolveDarkMode(root: HTMLElement = document.documentElement): boolean {
  const mode = root.getAttribute("data-theme") || "auto";
  if (mode === "dark") {
    return true;
  }
  if (mode === "light") {
    return false;
  }
  const systemTheme = root.getAttribute("data-system-theme");
  if (systemTheme === "dark") {
    return true;
  }
  if (systemTheme === "light") {
    return false;
  }
  return window.matchMedia("(prefers-color-scheme: dark)").matches;
}

function resolveEditorBackground(root: HTMLElement, dark: boolean): string {
  if (hasWindowBackgroundImage(root)) {
    return readCssVar("--host-glass-secondary", root) || readCssVar("--surface-tertiary", root);
  }
  return dark ? "#1e1e1e" : "#ffffff";
}

function resolveLineHighlight(root: HTMLElement, dark: boolean, editorBg: string): string {
  if (hasWindowBackgroundImage(root)) {
    return readCssVar("--host-glass-tertiary", root) || readCssVar("--surface-tertiary", root) || editorBg;
  }
  return dark ? "#2a2a2a" : "#f3f3f3";
}

/** Theme extensions derived from ClipHost CSS tokens (glass wallpaper + light/dark). */
export function buildClipCodeMirrorThemeExtensions(
  root: HTMLElement = document.documentElement,
  mono = false
): Extension[] {
  const dark = resolveDarkMode(root);
  const editorBg = resolveEditorBackground(root, dark);
  const lineHighlight = resolveLineHighlight(root, dark, editorBg);
  const textColor = readCssVar("--text-primary", root) || (dark ? "#d4d4d4" : "#1e1e1e");
  const selectionBg =
    readCssVar("--accent-primary-subtle", root) || (dark ? "#264f7840" : "#add6ff80");
  const gutterColor = readCssVar("--text-tertiary", root) || (dark ? "#858585" : "#237893");
  const fontFamily = mono
    ? "ui-monospace, Consolas, 'Cascadia Mono', monospace"
    : "var(--font-family, system-ui, sans-serif)";

  return [
    EditorView.theme(
      {
        "&": {
          backgroundColor: editorBg,
          color: textColor,
          fontSize: "13px",
          borderRadius: "8px"
        },
        ".cm-content": {
          fontFamily,
          padding: "6px 0",
          caretColor: textColor
        },
        ".cm-gutters": {
          backgroundColor: editorBg,
          color: gutterColor,
          border: "none"
        },
        ".cm-activeLine": {
          backgroundColor: lineHighlight
        },
        "&.cm-focused .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection": {
          backgroundColor: selectionBg
        },
        ".cm-cursor, .cm-dropCursor": {
          borderLeftColor: textColor
        },
        ".cm-scroller": {
          lineHeight: "1.5"
        }
      },
      { dark }
    )
  ];
}

export type ClipCodeMirrorThemeSyncHandle = {
  readonly dispose: () => void;
};

/** Subscribe to theme / wallpaper changes and reconfigure CodeMirror theme extensions. */
export function subscribeClipCodeMirrorThemeSync(
  onThemeExtensions: (extensions: Extension[]) => void,
  getMono: () => boolean = () => false
): ClipCodeMirrorThemeSyncHandle {
  const root = document.documentElement;
  const sync = (): void => {
    onThemeExtensions(buildClipCodeMirrorThemeExtensions(root, getMono()));
  };

  sync();

  const mo = new MutationObserver(sync);
  mo.observe(root, { attributes: true, attributeFilter: ["class", "data-theme"] });

  const mq = window.matchMedia("(prefers-color-scheme: dark)");
  mq.addEventListener("change", sync);
  window.addEventListener(CeaClipThemeChangeEvent, sync);
  window.addEventListener(CeaWindowBackgroundImageChangeEvent, sync);

  return {
    dispose: () => {
      mo.disconnect();
      mq.removeEventListener("change", sync);
      window.removeEventListener(CeaClipThemeChangeEvent, sync);
      window.removeEventListener(CeaWindowBackgroundImageChangeEvent, sync);
    }
  };
}
