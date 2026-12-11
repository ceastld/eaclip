import { useMemo } from "react";
import ReactQuill from "react-quill";
import "react-quill/dist/quill.snow.css";
import { acceptHtmlEditorChange, clipboardHtmlEditorValue } from "../core/clipboardHtmlEditor";

export type ClipItemHtmlRichEditorProps = {
  value: string;
  onChange: (html: string) => void;
  /** When true, editor is read-only (e.g. loading next item). */
  disabled?: boolean;
  /** Remount editor when the clip item changes (clears Quill history). */
  documentKey: string;
};

const formats = [
  "header",
  "bold",
  "italic",
  "underline",
  "strike",
  "color",
  "background",
  "script",
  "list",
  "bullet",
  "indent",
  "blockquote",
  "code-block",
  "link"
];

/**
 * WYSIWYG HTML editor for clip HTML payload (Quill / react-quill).
 * Output is HTML string compatible with existing `htmlData` PATCH flow.
 */
export function ClipItemHtmlRichEditor(props: ClipItemHtmlRichEditorProps): JSX.Element {
  const { value, onChange, disabled, documentKey } = props;
  const editorValue = useMemo(() => clipboardHtmlEditorValue(value || ""), [value]);
  const modules = useMemo(
    () => ({
      toolbar: [
        [{ header: [1, 2, 3, false] }],
        ["bold", "italic", "underline", "strike"],
        [{ color: [] }, { background: [] }],
        [{ script: "sub" }, { script: "super" }],
        [{ list: "ordered" }, { list: "bullet" }],
        [{ indent: "-1" }, { indent: "+1" }],
        ["blockquote", "code-block"],
        ["link"],
        ["clean"]
      ]
    }),
    []
  );

  return (
    <div className="clip-item-html-rich" key={documentKey}>
      <ReactQuill
        theme="snow"
        value={editorValue}
        onChange={(html, _delta, source) => {
          if (acceptHtmlEditorChange(source, disabled)) onChange(typeof html === "string" ? html : "");
        }}
        modules={modules}
        formats={formats}
        readOnly={!!disabled}
        placeholder="在此编辑富文本…"
      />
    </div>
  );
}
