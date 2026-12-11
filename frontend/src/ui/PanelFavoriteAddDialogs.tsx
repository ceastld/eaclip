export type PanelAddDialogKind = "text" | "batch" | "folder" | null;

export type PanelFavoriteAddDialogsProps = {
  dialog: PanelAddDialogKind;
  addLoading: boolean;
  addDialogError: string;
  addTextDraft: string;
  addBatchDraft: string;
  addFolderTitle: string;
  onClose: () => void;
  onAddTextDraftChange: (value: string) => void;
  onAddBatchDraftChange: (value: string) => void;
  onAddFolderTitleChange: (value: string) => void;
  onSubmitText: () => void;
  onSubmitBatch: () => void;
  onSubmitFolder: () => void;
};

export function PanelFavoriteAddDialogs(props: PanelFavoriteAddDialogsProps): JSX.Element | null {
  const {
    dialog,
    addLoading,
    addDialogError,
    addTextDraft,
    addBatchDraft,
    addFolderTitle,
    onClose,
    onAddTextDraftChange,
    onAddBatchDraftChange,
    onAddFolderTitleChange,
    onSubmitText,
    onSubmitBatch,
    onSubmitFolder
  } = props;

  if (!dialog) {
    return null;
  }

  if (dialog === "text") {
    return (
      <div className="favorites-rename-overlay" onDoubleClick={onClose}>
        <div
          className="favorites-rename-dialog"
          role="dialog"
          aria-modal="true"
          aria-label="添加文本"
          onDoubleClick={(event) => event.stopPropagation()}
        >
          <button type="button" className="favorites-rename-close" aria-label="关闭" onClick={onClose}>
            ×
          </button>
          <h3>添加文本</h3>
          {addDialogError ? <p className="favorites-error">{addDialogError}</p> : null}
          <textarea
            value={addTextDraft}
            rows={6}
            onChange={(event) => onAddTextDraftChange(event.target.value)}
            placeholder="输入要收藏的文本…"
            disabled={addLoading}
            autoFocus
            onKeyDown={(event) => {
              if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
                event.preventDefault();
                onSubmitText();
              }
            }}
          />
          <div className="favorites-rename-actions">
            <button type="button" onClick={onClose} disabled={addLoading}>
              取消
            </button>
            <button type="button" onClick={onSubmitText} disabled={addLoading || !addTextDraft.trim()}>
              确认添加
            </button>
          </div>
        </div>
      </div>
    );
  }

  if (dialog === "batch") {
    return (
      <div className="favorites-rename-overlay" onDoubleClick={onClose}>
        <div
          className="favorites-rename-dialog"
          role="dialog"
          aria-modal="true"
          aria-label="批量添加文本"
          onDoubleClick={(event) => event.stopPropagation()}
        >
          <button type="button" className="favorites-rename-close" aria-label="关闭" onClick={onClose}>
            ×
          </button>
          <h3>批量添加文本</h3>
          <p className="favorites-add-dialog-hint">一行一条收藏，空行会被忽略。</p>
          {addDialogError ? <p className="favorites-error">{addDialogError}</p> : null}
          <textarea
            value={addBatchDraft}
            rows={8}
            onChange={(event) => onAddBatchDraftChange(event.target.value)}
            placeholder={"第一行\n第二行"}
            disabled={addLoading}
            autoFocus
          />
          <div className="favorites-rename-actions">
            <button type="button" onClick={onClose} disabled={addLoading}>
              取消
            </button>
            <button type="button" onClick={onSubmitBatch} disabled={addLoading || !addBatchDraft.trim()}>
              确认添加
            </button>
          </div>
        </div>
      </div>
    );
  }

  return (
    <div className="favorites-rename-overlay" onDoubleClick={onClose}>
      <div
        className="favorites-rename-dialog"
        role="dialog"
        aria-modal="true"
        aria-label="添加收藏夹"
        onDoubleClick={(event) => event.stopPropagation()}
      >
        <button type="button" className="favorites-rename-close" aria-label="关闭" onClick={onClose}>
          ×
        </button>
        <h3>添加收藏夹</h3>
        {addDialogError ? <p className="favorites-error">{addDialogError}</p> : null}
        <input
          value={addFolderTitle}
          onChange={(event) => onAddFolderTitleChange(event.target.value)}
          placeholder="收藏夹名称（可选）"
          disabled={addLoading}
          autoFocus
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              onSubmitFolder();
            }
          }}
        />
        <div className="favorites-rename-actions">
          <button type="button" onClick={onClose} disabled={addLoading}>
            取消
          </button>
          <button type="button" onClick={onSubmitFolder} disabled={addLoading}>
            确认添加
          </button>
        </div>
      </div>
    </div>
  );
}
