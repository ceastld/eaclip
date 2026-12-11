import { useEffect, useMemo, useState } from "react";

import type {
  TextActionDto,
  TextActionEditorDraft,
  TextActionEnumOption,
  TextActionTypeId,
  TextActionTypeOption
} from "../core/textActionTypes";
import {
  buildTextActionUpsertPayload,
  createDefaultTextActionData,
  regexOptionFlags,
  toggleRegexOption,
  toEditorDraft
} from "../core/textActionTypes";
import { clipApi } from "../core/apiClient";

type TextActionEditorDrawerProps = {
  open: boolean;
  action: TextActionDto | null;
  createGroup: string;
  types: TextActionTypeOption[];
  internalTypes: TextActionEnumOption[];
  regexOptions: TextActionEnumOption[];
  onClose: () => void;
  onSaved: (action: TextActionDto) => void;
};

function updateDraftField<K extends keyof TextActionEditorDraft>(
  draft: TextActionEditorDraft,
  key: K,
  value: TextActionEditorDraft[K]
): TextActionEditorDraft {
  return { ...draft, [key]: value };
}

function updateDraftData(
  draft: TextActionEditorDraft,
  patch: Record<string, unknown>
): TextActionEditorDraft {
  return { ...draft, data: { ...draft.data, ...patch } };
}

export function TextActionEditorDrawer(props: TextActionEditorDrawerProps): JSX.Element | null {
  const { open, action, createGroup, types, internalTypes, regexOptions, onClose, onSaved } = props;
  const [draft, setDraft] = useState<TextActionEditorDraft>(() => toEditorDraft(action, createGroup));
  const [dataCache, setDataCache] = useState<Partial<Record<TextActionTypeId, Record<string, unknown>>>>({});
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (!open) {
      return;
    }
    const nextDraft = toEditorDraft(action, createGroup);
    setDraft(nextDraft);
    setDataCache({ [nextDraft.type]: nextDraft.data });
    setError("");
  }, [action, createGroup, open]);

  const typeNeedInput = useMemo(
    () => types.find((item) => item.id === draft.type)?.needInput ?? true,
    [draft.type, types]
  );

  if (!open) {
    return null;
  }

  const onTypeChange = (nextType: TextActionTypeId): void => {
    setDataCache((prev) => ({ ...prev, [draft.type]: draft.data }));
    const cached = dataCache[nextType] ?? createDefaultTextActionData(nextType);
    setDraft((prev) => ({
      ...prev,
      type: nextType,
      data: { ...cached }
    }));
  };

  const onSave = async (): Promise<void> => {
    if (!draft.title.trim()) {
      setError("请填写标题");
      return;
    }

    setSaving(true);
    setError("");
    try {
      const saved = await clipApi.upsertTextAction(buildTextActionUpsertPayload(draft));
      onSaved(saved);
      onClose();
    } catch (err) {
      setError((err as Error).message || "保存失败");
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="main-host-text-action-editor-overlay" role="presentation" onClick={onClose}>
      <div
        className="main-host-text-action-editor"
        role="dialog"
        aria-modal="true"
        aria-labelledby="text-action-editor-title"
        onClick={(e) => e.stopPropagation()}
      >
        <header className="main-host-text-action-editor-head">
          <h2 id="text-action-editor-title">{action ? "编辑文本操作" : "添加文本操作"}</h2>
          <button type="button" className="main-host-text-action-icon-btn" onClick={onClose} aria-label="关闭">
            ×
          </button>
        </header>

        <div className="main-host-text-action-editor-body">
          {error ? <p className="main-host-data-alert is-error">{error}</p> : null}

          <div className="main-host-text-action-general-grid">
            <label className="main-host-text-action-field main-host-text-action-field--wide">
              <span>标题</span>
              <input
                className="main-host-text-action-control"
                value={draft.title}
                onChange={(e) => setDraft((prev) => updateDraftField(prev, "title", e.target.value))}
                autoFocus
              />
            </label>

            <label className="main-host-text-action-field">
              <span>分组</span>
              <input
                className="main-host-text-action-control"
                value={draft.group}
                onChange={(e) => setDraft((prev) => updateDraftField(prev, "group", e.target.value))}
                placeholder="未分组"
              />
            </label>

            <label className="main-host-text-action-field">
              <span>类型</span>
              <select
                className="main-host-text-action-control"
                value={draft.type}
                onChange={(e) => onTypeChange(e.target.value as TextActionTypeId)}
              >
                {types.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.label}
                  </option>
                ))}
              </select>
            </label>

            <label className="main-host-text-action-field main-host-text-action-field--full">
              <span>描述</span>
              <textarea
                className="main-host-text-action-textarea main-host-text-action-textarea--compact"
                rows={2}
                value={draft.description}
                onChange={(e) => setDraft((prev) => updateDraftField(prev, "description", e.target.value))}
                placeholder="可选，用于菜单提示"
              />
            </label>
          </div>

          <div className="main-host-text-action-type-panel">
            <div className="main-host-text-action-section-title">操作参数</div>
            {draft.type === "Internal" ? (
              <label className="main-host-text-action-field">
                <span>内置操作</span>
                <select
                  className="main-host-text-action-control"
                  value={String(draft.data.Type ?? "RemoveEmptyLine")}
                  onChange={(e) => setDraft((prev) => updateDraftData(prev, { Type: e.target.value }))}
                >
                  {internalTypes.map((item) => (
                    <option key={item.id} value={item.id}>
                      {item.label}
                    </option>
                  ))}
                </select>
              </label>
            ) : null}

            {draft.type === "SingleReplace" ? (
              <>
                <label className="main-host-text-action-field">
                  <span>查找内容</span>
                  <textarea
                    className="main-host-text-action-textarea"
                    rows={3}
                    value={String(draft.data.Pattern ?? "")}
                    onChange={(e) => setDraft((prev) => updateDraftData(prev, { Pattern: e.target.value }))}
                  />
                </label>
                <label className="main-host-text-action-field">
                  <span>替换为</span>
                  <textarea
                    className="main-host-text-action-textarea"
                    rows={3}
                    value={String(draft.data.ReplaceMent ?? "")}
                    onChange={(e) => setDraft((prev) => updateDraftData(prev, { ReplaceMent: e.target.value }))}
                  />
                </label>
                <label className="main-host-text-action-check">
                  <input
                    type="checkbox"
                    checked={Boolean(draft.data.EscapePattern)}
                    onChange={(e) => setDraft((prev) => updateDraftData(prev, { EscapePattern: e.target.checked }))}
                  />
                  <span>转义查找内容（\t \r \n）</span>
                </label>
                <label className="main-host-text-action-check">
                  <input
                    type="checkbox"
                    checked={draft.data.EscapeReplaceMent !== false}
                    onChange={(e) => setDraft((prev) => updateDraftData(prev, { EscapeReplaceMent: e.target.checked }))}
                  />
                  <span>转义替换为（\t \r \n）</span>
                </label>
                <label className="main-host-text-action-check">
                  <input
                    type="checkbox"
                    checked={Boolean(draft.data.UseRegex)}
                    onChange={(e) => setDraft((prev) => updateDraftData(prev, { UseRegex: e.target.checked }))}
                  />
                  <span>使用正则替换</span>
                </label>
                {Boolean(draft.data.UseRegex) ? (
                  <div className="main-host-text-action-regex-options">
                    {regexOptions.map((item) => (
                      <label key={item.id} className="main-host-text-action-check">
                        <input
                          type="checkbox"
                          checked={regexOptionFlags(draft.data, item.id)}
                          onChange={(e) =>
                            setDraft((prev) => ({
                              ...prev,
                              data: toggleRegexOption(prev.data, item.id, e.target.checked)
                            }))
                          }
                        />
                        <span>{item.label}</span>
                      </label>
                    ))}
                  </div>
                ) : null}
              </>
            ) : null}

            {draft.type === "ZExpression" ? (
              <label className="main-host-text-action-field">
                <span>表达式</span>
                <textarea
                  className="main-host-text-action-textarea"
                  rows={4}
                  value={String(draft.data.Expresstion ?? "$={text}")}
                  onChange={(e) => setDraft((prev) => updateDraftData(prev, { Expresstion: e.target.value }))}
                />
                <span className="main-host-text-action-hint">可用变量：{"{text}"}、{"{list}"}</span>
              </label>
            ) : null}

            {draft.type === "QuickerAction" ? (
              <label className="main-host-text-action-field">
                <span>动作 ID</span>
                <input
                  className="main-host-text-action-control"
                  value={String(draft.data.Id ?? "")}
                  onChange={(e) => setDraft((prev) => updateDraftData(prev, { Id: e.target.value }))}
                  placeholder="Quicker 动作 ID 或共享 ID"
                />
              </label>
            ) : null}

            {draft.type === "Pair" ? (
              <>
                <label className="main-host-text-action-field">
                  <span>前缀</span>
                  <textarea
                    className="main-host-text-action-textarea"
                    rows={2}
                    value={String(draft.data.Prefix ?? "")}
                    onChange={(e) => setDraft((prev) => updateDraftData(prev, { Prefix: e.target.value }))}
                  />
                </label>
                <label className="main-host-text-action-field">
                  <span>后缀</span>
                  <textarea
                    className="main-host-text-action-textarea"
                    rows={2}
                    value={String(draft.data.Suffix ?? "")}
                    onChange={(e) => setDraft((prev) => updateDraftData(prev, { Suffix: e.target.value }))}
                  />
                </label>
                <label className="main-host-text-action-check">
                  <input
                    type="checkbox"
                    checked={Boolean(draft.data.MultiLines)}
                    onChange={(e) => setDraft((prev) => updateDraftData(prev, { MultiLines: e.target.checked }))}
                  />
                  <span>多行模式</span>
                </label>
                <label className="main-host-text-action-check">
                  <input
                    type="checkbox"
                    checked={Boolean(draft.data.Trim)}
                    onChange={(e) => setDraft((prev) => updateDraftData(prev, { Trim: e.target.checked }))}
                  />
                  <span>去除前后空白符</span>
                </label>
              </>
            ) : null}

            {draft.type === "Send" ? (
              <label className="main-host-text-action-field">
                <span>文本内容</span>
                <textarea
                  className="main-host-text-action-textarea"
                  rows={5}
                  value={String(draft.data.Text ?? "")}
                  onChange={(e) => setDraft((prev) => updateDraftData(prev, { Text: e.target.value }))}
                />
              </label>
            ) : null}
          </div>

          {typeNeedInput ? (
            <div className="main-host-text-action-simulate">
              <label className="main-host-text-action-check">
                <input
                  type="checkbox"
                  checked={draft.simulate}
                  onChange={(e) => setDraft((prev) => updateDraftField(prev, "simulate", e.target.checked))}
                />
                <span>模拟输入（不写入剪贴板）</span>
              </label>
              {draft.simulate ? (
                <label className="main-host-text-action-field main-host-text-action-field--inline">
                  <span>输入延迟（毫秒）</span>
                  <input
                    className="main-host-text-action-control main-host-text-action-delay"
                    type="number"
                    min={0}
                    max={100}
                    value={draft.simulateDelay}
                    onChange={(e) =>
                      setDraft((prev) =>
                        updateDraftField(prev, "simulateDelay", Math.max(0, Math.min(100, Number(e.target.value) || 0)))
                      )
                    }
                  />
                </label>
              ) : null}
            </div>
          ) : null}
        </div>

        <footer className="main-host-text-action-editor-foot">
          <button type="button" className="main-home-open-btn main-home-open-btn--ghost" onClick={onClose} disabled={saving}>
            取消
          </button>
          <button
            type="button"
            className="main-home-open-btn main-home-open-btn--accent"
            onClick={() => void onSave()}
            disabled={saving}
          >
            {saving ? "保存中…" : "保存"}
          </button>
        </footer>
      </div>
    </div>
  );
}
