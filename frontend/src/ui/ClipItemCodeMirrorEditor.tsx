import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { Compartment, EditorState, type Extension } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import { useEffect, useLayoutEffect, useMemo, useRef } from "react";
import type { DetectedEditorLanguage } from "../core/detectEditorLanguageFromText";
import {
  buildClipCodeMirrorThemeExtensions,
  subscribeClipCodeMirrorThemeSync
} from "./codemirrorClipHostTheme";
import { buildLanguageExtension, type ClipEditorLanguage } from "./codemirrorLanguageSupport";

export type ClipItemCodeMirrorLanguage = DetectedEditorLanguage;

export type ClipItemCodeMirrorEditorProps = {
  value: string;
  onChange: (value: string) => void;
  language: ClipItemCodeMirrorLanguage;
  disabled?: boolean;
  /** Use monospace stack (HTML / QQ payloads) */
  mono?: boolean;
  /**
   * Stable identity for the document (e.g. clip item id). When it changes, the editor replaces
   * text via a fresh state so undo does not span items.
   */
  documentKey?: string;
};

function buildEditorExtensions(
  languageCompartment: Compartment,
  themeCompartment: Compartment,
  editableCompartment: Compartment,
  language: ClipEditorLanguage,
  themeExtensions: Extension[],
  disabled: boolean,
  onDocChange: (value: string) => void
): Extension[] {
  return [
    history(),
    keymap.of([...defaultKeymap, ...historyKeymap, indentWithTab]),
    EditorView.lineWrapping,
    EditorView.updateListener.of((update) => {
      if (update.docChanged) {
        onDocChange(update.state.doc.toString());
      }
    }),
    languageCompartment.of(buildLanguageExtension(language)),
    themeCompartment.of(themeExtensions),
    editableCompartment.of(EditorView.editable.of(!disabled))
  ];
}

/**
 * CodeMirror 6 body editor for clip item panel.
 * One instance per mounted field; `documentKey` changes replace document state without remounting.
 */
export function ClipItemCodeMirrorEditor(props: ClipItemCodeMirrorEditorProps): JSX.Element {
  const { value, onChange, language, mono, documentKey, disabled = false } = props;
  const hostRef = useRef<HTMLDivElement>(null);
  const viewRef = useRef<EditorView | null>(null);
  const onChangeRef = useRef(onChange);
  const lastDocumentKeyRef = useRef<string | undefined>(undefined);
  const languageCompartment = useMemo(() => new Compartment(), []);
  const themeCompartment = useMemo(() => new Compartment(), []);
  const editableCompartment = useMemo(() => new Compartment(), []);
  const staticExtensionsRef = useRef<Extension[]>([]);
  const monoRef = useRef(mono ?? false);

  onChangeRef.current = onChange;
  monoRef.current = mono ?? false;

  useEffect(() => {
    const host = hostRef.current;
    if (!host) {
      return;
    }

    const themeExtensions = buildClipCodeMirrorThemeExtensions(document.documentElement, monoRef.current);
    staticExtensionsRef.current = buildEditorExtensions(
      languageCompartment,
      themeCompartment,
      editableCompartment,
      language,
      themeExtensions,
      disabled,
      (next) => {
        onChangeRef.current(next);
      }
    );

    const view = new EditorView({
      state: EditorState.create({
        doc: value,
        extensions: staticExtensionsRef.current
      }),
      parent: host
    });
    viewRef.current = view;
    if (documentKey !== undefined) {
      lastDocumentKeyRef.current = documentKey;
    }

    const themeHandle = subscribeClipCodeMirrorThemeSync((nextThemeExtensions) => {
      view.dispatch({
        effects: themeCompartment.reconfigure(nextThemeExtensions)
      });
    }, () => monoRef.current);

    return () => {
      themeHandle.dispose();
      view.destroy();
      viewRef.current = null;
      lastDocumentKeyRef.current = undefined;
    };
    // Mount once; compartments handle language/theme updates.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) {
      return;
    }
    view.dispatch({
      effects: languageCompartment.reconfigure(buildLanguageExtension(language))
    });
  }, [language, languageCompartment]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    view.dispatch({ effects: editableCompartment.reconfigure(EditorView.editable.of(!disabled)) });
  }, [disabled, editableCompartment]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) {
      return;
    }
    view.dispatch({
      effects: themeCompartment.reconfigure(
        buildClipCodeMirrorThemeExtensions(document.documentElement, mono ?? false)
      )
    });
  }, [mono, themeCompartment]);

  useLayoutEffect(() => {
    if (documentKey === undefined) {
      return;
    }
    const view = viewRef.current;
    if (!view) {
      return;
    }
    if (lastDocumentKeyRef.current === documentKey) {
      return;
    }
    lastDocumentKeyRef.current = documentKey;
    view.setState(
      EditorState.create({
        doc: value,
        extensions: staticExtensionsRef.current
      })
    );
  }, [documentKey, value]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) {
      return;
    }
    const current = view.state.doc.toString();
    if (value !== current) {
      view.dispatch({
        changes: { from: 0, to: view.state.doc.length, insert: value }
      });
    }
  }, [value]);

  return (
    <div className="clip-item-editor-codemirror-host">
      <div ref={hostRef} className="clip-item-editor-codemirror-editor-size" />
    </div>
  );
}
