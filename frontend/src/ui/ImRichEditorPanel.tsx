import { useCallback, useEffect, useRef } from "react";
import type { ImRichOriginToken, ImRichSegmentDto } from "../core/imRichTypes";
import { imRichOriginLabel } from "../core/imRichTypes";
import {
  deleteAdjacentImRichAtom,
  parseImRichEditorDom,
  populateImRichEditorDom,
  serializeImRichSegments
} from "./imRichEditorDom";

type ImRichEditorPanelProps = {
  origin: ImRichOriginToken;
  segments: ImRichSegmentDto[];
  onChange: (next: ImRichSegmentDto[]) => void;
  disabled?: boolean;
};

/** Single-surface WYSIWYG editor for IM rich text + inline images. */
export function ImRichEditorPanel({
  origin,
  segments,
  onChange,
  disabled = false
}: ImRichEditorPanelProps): JSX.Element {
  const surfaceRef = useRef<HTMLDivElement>(null);
  const lastSerializedRef = useRef<string | null>(null);

  useEffect(() => {
    const serialized = serializeImRichSegments(segments);
    if (serialized === lastSerializedRef.current) {
      return;
    }
    lastSerializedRef.current = serialized;
    const root = surfaceRef.current;
    if (!root) {
      return;
    }
    populateImRichEditorDom(root, segments);
  }, [segments]);

  const syncFromDom = useCallback(() => {
    const root = surfaceRef.current;
    if (!root) {
      return;
    }
    const next = parseImRichEditorDom(root);
    const serialized = serializeImRichSegments(next);
    lastSerializedRef.current = serialized;
    onChange(next);
  }, [onChange]);

  const handleInput = useCallback(() => {
    syncFromDom();
  }, [syncFromDom]);

  const handleKeyDown = useCallback(
    (event: React.KeyboardEvent<HTMLDivElement>) => {
      if (disabled) {
        return;
      }
      if (event.key !== "Backspace" && event.key !== "Delete") {
        return;
      }

      const root = surfaceRef.current;
      const sel = window.getSelection();
      if (!root || !sel || sel.rangeCount === 0) {
        return;
      }

      const range = sel.getRangeAt(0);
      if (!root.contains(range.commonAncestorContainer)) {
        return;
      }

      if (deleteAdjacentImRichAtom(root, range, event.key)) {
        event.preventDefault();
        syncFromDom();
      }
    },
    [disabled, syncFromDom]
  );

  const handlePaste = useCallback(
    (event: React.ClipboardEvent<HTMLDivElement>) => {
      if (disabled) {
        return;
      }
      event.preventDefault();
      const text = event.clipboardData.getData("text/plain");
      if (!text) {
        return;
      }
      document.execCommand("insertText", false, text);
      syncFromDom();
    },
    [disabled, syncFromDom]
  );

  return (
    <div className="im-rich-editor" role="group" aria-label="IM 图文内容">
      <div className="im-rich-editor-head">
        <span className="clip-item-editor-label">图文内容</span>
        <span className="im-rich-editor-origin-badge">{imRichOriginLabel(origin)}</span>
      </div>

      <div
        ref={surfaceRef}
        className="im-rich-editor-surface"
        contentEditable={disabled ? false : true}
        suppressContentEditableWarning
        role="textbox"
        aria-multiline="true"
        aria-label="图文混排编辑区"
        data-placeholder="在此编辑文本，图片与文本混排显示…"
        onInput={handleInput}
        onBlur={syncFromDom}
        onKeyDown={handleKeyDown}
        onPaste={handlePaste}
      />

      <p className="im-rich-editor-hint clip-item-editor-muted">
        直接输入或编辑文本；图片在光标旁按 Backspace / Delete 可删除。保存时写入 IM 富文本格式。
      </p>
    </div>
  );
}
