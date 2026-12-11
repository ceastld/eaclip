import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useSearchParams } from "react-router-dom";

import { clipApi } from "../core/apiClient";
import type { TextActionDto, TextActionEnumOption, TextActionTypeOption } from "../core/textActionTypes";
import { buildTextActionGroups, filterTextActionsByGroup } from "../core/textActionTypes";
import { TextActionEditorDrawer } from "./TextActionEditorDrawer";

type GroupFilter = "all" | "ungrouped" | string;

function resolveCreateGroup(filter: GroupFilter): string {
  if (filter === "all" || filter === "ungrouped") {
    return "";
  }
  return filter;
}

export function MainHostTextActionSettingsPage(): JSX.Element {
  const [searchParams, setSearchParams] = useSearchParams();
  const [actions, setActions] = useState<TextActionDto[]>([]);
  const [types, setTypes] = useState<TextActionTypeOption[]>([]);
  const [internalTypes, setInternalTypes] = useState<TextActionEnumOption[]>([]);
  const [regexOptions, setRegexOptions] = useState<TextActionEnumOption[]>([]);
  const [groupFilter, setGroupFilter] = useState<GroupFilter>("all");
  const [loading, setLoading] = useState(true);
  const [actionsLoaded, setActionsLoaded] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [editorTarget, setEditorTarget] = useState<TextActionDto | null>(null);
  const [editorOpen, setEditorOpen] = useState(false);
  const loadRevisionRef = useRef(0);
  const consumedRequestRef = useRef<string | null>(null);

  const refresh = useCallback(async (): Promise<void> => {
    const revision = ++loadRevisionRef.current;
    setLoading(true);
    setError("");
    try {
      const response = await clipApi.getTextActions();
      if (revision !== loadRevisionRef.current) return;
      setActions(response.actions ?? []);
      setTypes(response.types ?? []);
      setInternalTypes(response.internalTypes ?? []);
      setRegexOptions(response.regexOptions ?? []);
      setActionsLoaded(true);
    } catch (err) {
      if (revision !== loadRevisionRef.current) return;
      setError((err as Error).message || "无法加载文本操作");
      setActions([]);
      setActionsLoaded(false);
    } finally {
      if (revision === loadRevisionRef.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    void refresh();
    return () => { ++loadRevisionRef.current; };
  }, [refresh]);

  useEffect(() => {
    const actionId = searchParams.get("actionId");
    const request = actionId !== null ? `edit:${actionId}`
      : searchParams.get("create") === "1" ? "create" : null;
    if (request === null) {
      consumedRequestRef.current = null;
      return;
    }
    if (loading || !actionsLoaded || consumedRequestRef.current === request) return;
    consumedRequestRef.current = request;
    // Consume this explicit menu request, preserving unrelated route options.
    // Subsequent list refreshes must not reset an already editable draft.
    const remaining = new URLSearchParams(searchParams);
    remaining.delete("actionId");
    remaining.delete("create");
    setSearchParams(remaining, { replace: true });
    if (actionId !== null) {
      const action = actions.find((item) => item.id === actionId);
      if (!action) {
        setEditorOpen(false);
        setEditorTarget(null);
        setError("未找到该文本操作");
        return;
      }
      setEditorTarget(action);
    } else {
      setEditorTarget(null);
    }
    setError("");
    setEditorOpen(true);
  }, [actions, actionsLoaded, loading, searchParams, setSearchParams]);

  const groupTabs = useMemo(() => {
    const namedGroups = buildTextActionGroups(actions);
    return [
      { id: "all" as const, label: "所有" },
      { id: "ungrouped" as const, label: "未分组" },
      ...namedGroups.map((group) => ({ id: group, label: group }))
    ];
  }, [actions]);

  const visibleActions = useMemo(
    () => filterTextActionsByGroup(actions, groupFilter),
    [actions, groupFilter]
  );

  const openCreate = (): void => {
    setEditorTarget(null);
    setEditorOpen(true);
  };

  const openEdit = (action: TextActionDto): void => {
    setEditorTarget(action);
    setEditorOpen(true);
  };

  const closeEditor = (): void => {
    setEditorOpen(false);
    setEditorTarget(null);
  };

  const onDelete = async (action: TextActionDto): Promise<void> => {
    if (!window.confirm(`确认删除「${action.title || action.summary || "未命名"}」？此操作不可恢复。`)) {
      return;
    }

    setError("");
    setNotice("");
    try {
      await clipApi.deleteTextAction(action.id);
      setNotice("已删除");
      await refresh();
    } catch (err) {
      setError((err as Error).message || "删除失败");
    }
  };

  const onSaved = async (_saved: TextActionDto): Promise<void> => {
    setNotice(editorTarget ? "已保存" : "已添加");
    await refresh();
  };

  return (
    <div className="main-host-text-action-page">
      <header className="main-host-text-action-head">
        <div>
          <h1>文本操作</h1>
          <p>配置超级菜单中的文本处理动作，对当前选中文本执行替换、表达式或 Quicker 动作。</p>
        </div>
        <button
          type="button"
          className="main-home-open-btn main-home-open-btn--accent"
          disabled={loading}
          onClick={openCreate}
        >
          添加
        </button>
      </header>

      {error ? <p className="main-host-data-alert is-error">{error}</p> : null}
      {notice ? <p className="main-host-data-alert is-notice">{notice}</p> : null}

      <div className="main-host-text-action-tabs" role="tablist" aria-label="文本操作分组">
        {groupTabs.map((tab) => (
          <button
            key={tab.id}
            type="button"
            role="tab"
            aria-selected={groupFilter === tab.id}
            className={[
              "main-host-text-action-tab",
              groupFilter === tab.id ? "is-active" : ""
            ]
              .filter(Boolean)
              .join(" ")}
            onClick={() => setGroupFilter(tab.id)}
          >
            {tab.label}
          </button>
        ))}
      </div>

      <section className="main-host-text-action-list" aria-label="文本操作列表">
        {loading ? <p className="main-host-text-action-empty">加载中…</p> : null}
        {!loading && visibleActions.length === 0 ? (
          <p className="main-host-text-action-empty">当前分组暂无文本操作。</p>
        ) : null}

        {!loading
          ? visibleActions.map((action) => (
              <article key={action.id} className="main-host-text-action-card">
                <div className="main-host-text-action-card-main">
                  <h3>{action.title || action.typeLabel || "未命名"}</h3>
                  <p>{action.description || action.summary || "无描述"}</p>
                  <div className="main-host-text-action-card-meta">
                    <span>{action.typeLabel}</span>
                    {action.group ? <span>{action.group}</span> : <span>未分组</span>}
                    {action.simulate ? <span>模拟输入</span> : null}
                  </div>
                </div>
                <div className="main-host-text-action-card-actions">
                  <button type="button" className="main-host-data-link" onClick={() => openEdit(action)}>
                    编辑
                  </button>
                  <button
                    type="button"
                    className="main-host-data-link main-host-data-link--danger"
                    onClick={() => void onDelete(action)}
                  >
                    删除
                  </button>
                </div>
              </article>
            ))
          : null}
      </section>

      <TextActionEditorDrawer
        open={editorOpen}
        action={editorTarget}
        createGroup={resolveCreateGroup(groupFilter)}
        types={types}
        internalTypes={internalTypes}
        regexOptions={regexOptions}
        onClose={closeEditor}
        onSaved={(saved) => void onSaved(saved)}
      />
    </div>
  );
}
