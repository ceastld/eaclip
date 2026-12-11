import { useCallback, useEffect } from "react";
import { useNavigate, useSearchParams } from "react-router-dom";
import { postClipboardHostChrome } from "../core/clipboardHostChrome";
import { ClipEditorMain } from "./ClipEditorMain";

/**
 * Dedicated non-ephemeral clip editor surface (opened from copy-toast right-click).
 * Independent from the fleeting toast; no clipboard list / sidebar chrome.
 */
export function ClipQuickEditPage(): JSX.Element {
  const [searchParams] = useSearchParams();
  const navigate = useNavigate();
  const itemId = searchParams.get("id")?.trim() || null;

  useEffect(() => {
    const route = itemId
      ? `/quick-edit?id=${encodeURIComponent(itemId)}`
      : "/quick-edit";
    postClipboardHostChrome(route, true, true);
  }, [itemId]);

  const close = useCallback((): void => {
    navigate("/clipboard", { replace: true });
  }, [navigate]);

  const onSaved = useCallback((): void => {
    // Keep the editor open after save so users can continue tweaking.
  }, []);

  return (
    <div className="clip-quick-edit-page" aria-label="剪贴项快速编辑">
      <header className="clip-quick-edit-header">
        <div className="clip-quick-edit-header-text">
          <h1 className="clip-quick-edit-title">快速编辑</h1>
          <p className="clip-quick-edit-subtitle">独立编辑窗口，不会随复制提示自动消失</p>
        </div>
        <button type="button" className="clip-quick-edit-close" onClick={close}>
          关闭
        </button>
      </header>
      <ClipEditorMain
        itemId={itemId}
        onClose={close}
        onSaved={onSaved}
        persistAfterSave
        enableEscapeClose
        className="clip-quick-edit-main"
        ariaLabel="剪贴项快速编辑"
        emptyContent={
          <div className="clip-editor-empty">
            <p className="clip-editor-empty-title">未指定条目</p>
            <p className="clip-editor-empty-desc">请从复制提示右键打开，或带上 URL 参数 <code>?id=</code>。</p>
          </div>
        }
      />
    </div>
  );
}
