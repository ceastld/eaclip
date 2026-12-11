import { useCallback, useEffect, useRef, useState } from "react";
import type { KeyboardEvent, PointerEvent as ReactPointerEvent } from "react";
import { resolveVerticalDropZone } from "../core/sortableGapPreview";
import { fileNameFromPath, middleEllipsisPath } from "./clipLikeEditorShared";
import { IconControl } from "./IconControl";

export type ClipItemFilePathListEditorProps = {
  documentKey: string;
  paths: string[];
  onChange: (paths: string[]) => void;
  disabled?: boolean;
  idPrefix?: string;
};

type PathDropTarget = {
  index: number;
  zone: "before" | "after";
};

type PathDragState = {
  sourceIndex: number;
  pointerId: number;
  startX: number;
  startY: number;
  dragging: boolean;
  handleElement: HTMLButtonElement | null;
};

const pathDragThresholdPx = 4;
const pathDisplayMinChars = 16;
/** Approximate monospace char width at 12px for ResizeObserver sizing. */
const pathDisplayCharWidthPx = 6.8;

type FilePathRowInputProps = {
  id: string;
  index: number;
  value: string;
  disabled: boolean;
  editing: boolean;
  onBeginEdit: () => void;
  onEndEdit: () => void;
  onChange: (value: string) => void;
  onKeyDown: (e: KeyboardEvent<HTMLInputElement>) => void;
};

function FilePathRowInput(props: FilePathRowInputProps): JSX.Element {
  const { id, index, value, disabled, editing, onBeginEdit, onEndEdit, onChange, onKeyDown } = props;
  const containerRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const [maxChars, setMaxChars] = useState(48);

  useEffect(() => {
    const el = containerRef.current;
    if (!el) {
      return;
    }
    const update = (): void => {
      const width = el.clientWidth;
      setMaxChars(Math.max(pathDisplayMinChars, Math.floor(width / pathDisplayCharWidthPx)));
    };
    update();
    const observer = new ResizeObserver(update);
    observer.observe(el);
    return () => {
      observer.disconnect();
    };
  }, []);

  useEffect(() => {
    if (!editing) {
      return;
    }
    const input = inputRef.current;
    input?.focus();
    input?.select();
  }, [editing]);

  const trimmed = value.trim();
  const displayText = trimmed ? middleEllipsisPath(trimmed, maxChars) : "";

  return (
    <div ref={containerRef} className="clip-item-file-path-row-main-inner">
      {editing ? (
        <input
          ref={inputRef}
          type="text"
          className="clip-item-editor-input clip-item-file-path-row-input"
          value={value}
          onChange={(e) => onChange(e.target.value)}
          onKeyDown={onKeyDown}
          onBlur={onEndEdit}
          placeholder="输入或粘贴完整路径…"
          disabled={disabled}
          spellCheck={false}
          autoComplete="off"
          data-fp-index={index}
          aria-label={`路径 ${index + 1}`}
          title={trimmed || undefined}
          id={id}
        />
      ) : (
        <button
          type="button"
          className="clip-item-file-path-row-display"
          disabled={disabled}
          onClick={onBeginEdit}
          aria-label={`路径 ${index + 1}`}
          title={trimmed || undefined}
          id={id}
        >
          {displayText ? (
            <span className="clip-item-file-path-row-display-text">{displayText}</span>
          ) : (
            <span className="clip-item-file-path-row-display-placeholder">输入或粘贴完整路径…</span>
          )}
        </button>
      )}
    </div>
  );
}

/** Split clipboard / bulk text into path lines (newline or comma separated). */
export function parseFilePathLinesFromText(raw: string): string[] {
  const lines = raw
    .split(/\r?\n/u)
    .flatMap((line) => line.split(","))
    .map((p) => p.trim())
    .filter((p) => p.length > 0);
  const seen = new Set<string>();
  const out: string[] = [];
  for (const p of lines) {
    const key = p.toLowerCase();
    if (seen.has(key)) {
      continue;
    }
    seen.add(key);
    out.push(p);
  }
  return out;
}

function applyPathDrop(paths: string[], fromIndex: number, target: PathDropTarget): string[] {
  let insertAt = target.zone === "before" ? target.index : target.index + 1;
  if (fromIndex < insertAt) {
    insertAt -= 1;
  }
  if (fromIndex === insertAt) {
    return paths;
  }
  const next = [...paths];
  const [item] = next.splice(fromIndex, 1);
  if (item === undefined) {
    return paths;
  }
  next.splice(insertAt, 0, item);
  return next;
}

function resolvePathRowDropTarget(
  clientY: number,
  rowCount: number,
  rowElements: ReadonlyMap<number, HTMLDivElement>
): PathDropTarget | null {
  if (rowCount === 0) {
    return null;
  }

  for (let index = 0; index < rowCount; index += 1) {
    const row = rowElements.get(index);
    if (!row) {
      continue;
    }
    const rect = row.getBoundingClientRect();
    if (clientY >= rect.top && clientY <= rect.bottom) {
      return { index, zone: resolveVerticalDropZone(rect, clientY) };
    }
  }

  const firstRow = rowElements.get(0);
  if (firstRow) {
    const firstRect = firstRow.getBoundingClientRect();
    if (clientY < firstRect.top) {
      return { index: 0, zone: "before" };
    }
  }

  const lastIndex = rowCount - 1;
  const lastRow = rowElements.get(lastIndex);
  if (lastRow) {
    const lastRect = lastRow.getBoundingClientRect();
    if (clientY > lastRect.bottom) {
      return { index: lastIndex, zone: "after" };
    }
  }

  return null;
}

export function ClipItemFilePathListEditor(props: ClipItemFilePathListEditorProps): JSX.Element {
  const { documentKey, paths, onChange, disabled = false, idPrefix = "clip-fp" } = props;
  const [pasteOpen, setPasteOpen] = useState(false);
  const [pasteDraft, setPasteDraft] = useState("");
  const [pasteError, setPasteError] = useState("");
  const [draggingIndex, setDraggingIndex] = useState<number | null>(null);
  const [dropTarget, setDropTarget] = useState<PathDropTarget | null>(null);
  const [editingIndex, setEditingIndex] = useState<number | null>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const rowRefs = useRef<Map<number, HTMLDivElement>>(new Map());
  const dragRef = useRef<PathDragState | null>(null);
  const dropTargetRef = useRef<PathDropTarget | null>(null);
  const pathsRef = useRef(paths);
  const onChangeRef = useRef(onChange);
  const disabledRef = useRef(disabled);

  pathsRef.current = paths;
  onChangeRef.current = onChange;
  disabledRef.current = disabled;
  dropTargetRef.current = dropTarget;

  const focusRowInput = useCallback((index: number): void => {
    setEditingIndex(index);
  }, []);

  const setRowRef = useCallback((index: number, element: HTMLDivElement | null): void => {
    if (element) {
      rowRefs.current.set(index, element);
      return;
    }
    rowRefs.current.delete(index);
  }, []);

  const updatePathAt = useCallback(
    (index: number, value: string): void => {
      const next = [...paths];
      next[index] = value;
      onChange(next);
    },
    [onChange, paths]
  );

  const removePathAt = useCallback(
    (index: number): void => {
      onChange(paths.filter((_, i) => i !== index));
    },
    [onChange, paths]
  );

  const movePath = useCallback(
    (index: number, delta: number): void => {
      const j = index + delta;
      if (j < 0 || j >= paths.length) {
        return;
      }
      const next = [...paths];
      const t = next[index]!;
      next[index] = next[j]!;
      next[j] = t;
      onChange(next);
      focusRowInput(j);
    },
    [focusRowInput, onChange, paths]
  );

  const addEmptyPath = useCallback((): void => {
    const next = [...paths, ""];
    onChange(next);
    window.requestAnimationFrame(() => {
      focusRowInput(next.length - 1);
    });
  }, [focusRowInput, onChange, paths]);

  const appendPaths = useCallback(
    (incoming: string[]): void => {
      if (incoming.length === 0) {
        return;
      }
      const existing = new Set(paths.map((p) => p.trim().toLowerCase()).filter(Boolean));
      const merged = [...paths];
      for (const p of incoming) {
        const key = p.toLowerCase();
        if (existing.has(key)) {
          continue;
        }
        existing.add(key);
        merged.push(p);
      }
      onChange(merged);
    },
    [onChange, paths]
  );

  const pasteFromClipboard = useCallback(async (): Promise<void> => {
    setPasteError("");
    try {
      const text = await navigator.clipboard.readText();
      const parsed = parseFilePathLinesFromText(text);
      if (parsed.length === 0) {
        setPasteError("剪贴板中没有可识别的路径");
        return;
      }
      appendPaths(parsed);
    } catch {
      setPasteError("无法读取剪贴板，请使用下方批量粘贴");
      setPasteOpen(true);
    }
  }, [appendPaths]);

  const applyBulkPaste = useCallback((): void => {
    const parsed = parseFilePathLinesFromText(pasteDraft);
    if (parsed.length === 0) {
      setPasteError("没有可添加的路径");
      return;
    }
    appendPaths(parsed);
    setPasteDraft("");
    setPasteError("");
    setPasteOpen(false);
  }, [appendPaths, pasteDraft]);

  const sortByFileName = useCallback((): void => {
    onChange(
      [...paths].sort((a, b) =>
        fileNameFromPath(a).localeCompare(fileNameFromPath(b), undefined, { sensitivity: "base" })
      )
    );
  }, [onChange, paths]);

  const onHandlePointerDown = useCallback(
    (index: number, ev: ReactPointerEvent<HTMLButtonElement>): void => {
      if (disabledRef.current || ev.button !== 0 || !ev.isPrimary) {
        return;
      }
      dragRef.current = {
        sourceIndex: index,
        pointerId: ev.pointerId,
        startX: ev.clientX,
        startY: ev.clientY,
        dragging: false,
        handleElement: ev.currentTarget
      };
      ev.currentTarget.setPointerCapture(ev.pointerId);
      ev.preventDefault();
    },
    []
  );

  useEffect(() => {
    const releaseCapture = (state: PathDragState): void => {
      const el = state.handleElement;
      if (el?.hasPointerCapture(state.pointerId)) {
        el.releasePointerCapture(state.pointerId);
      }
    };

    const clearDragUi = (): void => {
      dragRef.current = null;
      dropTargetRef.current = null;
      setDraggingIndex(null);
      setDropTarget(null);
    };

    const onPointerMove = (ev: globalThis.PointerEvent): void => {
      const state = dragRef.current;
      if (!state || ev.pointerId !== state.pointerId) {
        return;
      }

      const moved = Math.hypot(ev.clientX - state.startX, ev.clientY - state.startY);
      if (!state.dragging && moved < pathDragThresholdPx) {
        return;
      }

      if (!state.dragging) {
        state.dragging = true;
        setEditingIndex(null);
        setDraggingIndex(state.sourceIndex);
      }

      ev.preventDefault();
      const target = resolvePathRowDropTarget(ev.clientY, pathsRef.current.length, rowRefs.current);
      dropTargetRef.current = target;
      setDropTarget(target);
    };

    const onPointerUp = (ev: globalThis.PointerEvent): void => {
      const state = dragRef.current;
      if (!state || ev.pointerId !== state.pointerId) {
        return;
      }

      const { dragging, sourceIndex } = state;
      const target = dropTargetRef.current;
      releaseCapture(state);
      clearDragUi();

      if (!dragging || disabledRef.current) {
        return;
      }

      ev.preventDefault();
      if (!target) {
        return;
      }

      const next = applyPathDrop(pathsRef.current, sourceIndex, target);
      if (next !== pathsRef.current) {
        onChangeRef.current(next);
      }
    };

    const onPointerCancel = (ev: globalThis.PointerEvent): void => {
      const state = dragRef.current;
      if (!state || ev.pointerId !== state.pointerId) {
        return;
      }
      releaseCapture(state);
      clearDragUi();
    };

    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", onPointerUp);
    window.addEventListener("pointercancel", onPointerCancel);
    return () => {
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("pointerup", onPointerUp);
      window.removeEventListener("pointercancel", onPointerCancel);
    };
  }, []);

  const onRowKeyDown = (index: number, e: KeyboardEvent<HTMLInputElement>): void => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      if (index === paths.length - 1) {
        addEmptyPath();
      } else {
        setEditingIndex(index + 1);
      }
    }
    if (e.key === "ArrowUp" && e.altKey) {
      e.preventDefault();
      movePath(index, -1);
    }
    if (e.key === "ArrowDown" && e.altKey) {
      e.preventDefault();
      movePath(index, 1);
    }
  };

  const listDragging = draggingIndex !== null;

  return (
    <div
      className={`clip-item-file-path-list-editor${listDragging ? " is-dragging" : ""}`}
      role="group"
      aria-label="文件路径列表"
    >
      <div className="clip-item-file-path-list-toolbar">
        <button
          type="button"
          className="clip-item-editor-btn clip-item-editor-btn-compact"
          disabled={disabled}
          onClick={() => addEmptyPath()}
        >
          添加路径
        </button>
        <button
          type="button"
          className="clip-item-editor-btn clip-item-editor-btn-compact"
          disabled={disabled}
          onClick={() => void pasteFromClipboard()}
        >
          从剪贴板粘贴
        </button>
        <button
          type="button"
          className="clip-item-editor-btn clip-item-editor-btn-compact"
          disabled={disabled || paths.length < 2}
          onClick={() => sortByFileName()}
        >
          按文件名排序
        </button>
        <button
          type="button"
          className="clip-item-editor-btn clip-item-editor-btn-compact clip-item-file-path-list-toolbar-ghost"
          disabled={disabled}
          onClick={() => setPasteOpen((v) => !v)}
          aria-expanded={pasteOpen}
        >
          批量粘贴…
        </button>
      </div>

      {pasteError ? <p className="clip-item-editor-error clip-item-file-path-list-error">{pasteError}</p> : null}

      {pasteOpen ? (
        <div className="clip-item-file-path-bulk-paste" role="group" aria-label="批量粘贴路径">
          <p className="clip-item-editor-muted">每行一条路径，也可用英文逗号分隔。</p>
          <textarea
            className="clip-item-editor-textarea clip-item-editor-textarea-mono clip-item-file-path-bulk-textarea"
            rows={4}
            value={pasteDraft}
            onChange={(e) => setPasteDraft(e.target.value)}
            placeholder={"C:\\path\\a.txt\nD:\\path\\b.pdf"}
            disabled={disabled}
            spellCheck={false}
          />
          <div className="clip-item-file-path-bulk-actions">
            <button type="button" className="clip-item-editor-btn clip-item-editor-btn-compact" onClick={() => setPasteOpen(false)}>
              取消
            </button>
            <button
              type="button"
              className="clip-item-editor-btn clip-item-editor-btn-compact clip-item-editor-btn-primary"
              disabled={disabled || !pasteDraft.trim()}
              onClick={() => applyBulkPaste()}
            >
              添加到列表
            </button>
          </div>
        </div>
      ) : null}

      <div
        ref={listRef}
        className="clip-item-file-path-rows"
        key={documentKey}
        data-path-count={paths.length}
      >
        {paths.length === 0 ? (
          <div className="clip-item-file-path-empty-state">
            <p>暂无路径。可添加、粘贴，或从剪贴板导入。</p>
            <button
              type="button"
              className="clip-item-editor-btn clip-item-editor-btn-compact"
              disabled={disabled}
              onClick={() => addEmptyPath()}
            >
              添加第一条路径
            </button>
          </div>
        ) : (
          paths.map((pathValue, index) => {
            const rowId = `${idPrefix}-${documentKey}-${index}`;
            const isDragging = draggingIndex === index;
            const isDropBefore = dropTarget?.index === index && dropTarget.zone === "before";
            const isDropAfter = dropTarget?.index === index && dropTarget.zone === "after";
            return (
              <div
                key={rowId}
                ref={(el) => setRowRef(index, el)}
                className={[
                  "clip-item-file-path-row",
                  isDragging ? "is-dragging" : "",
                  isDropBefore ? "is-drop-before" : "",
                  isDropAfter ? "is-drop-after" : ""
                ]
                  .filter(Boolean)
                  .join(" ")}
              >
                <div className="clip-item-file-path-row-lead">
                  <button
                    type="button"
                    className="clip-item-file-path-drag-handle"
                    disabled={disabled || paths.length < 2}
                    aria-label={`拖拽调整路径 ${index + 1} 顺序`}
                    title="拖拽排序"
                    onPointerDown={(ev) => onHandlePointerDown(index, ev)}
                  >
                    <span className="clip-item-file-path-drag-grip" aria-hidden="true" />
                  </button>
                  {pathValue.trim() ? (
                    <IconControl file={pathValue.trim()} size={16} />
                  ) : (
                    <span className="clip-item-file-path-row-icon-placeholder" aria-hidden="true" />
                  )}
                </div>
                <div className="clip-item-file-path-row-main">
                  <FilePathRowInput
                    id={rowId}
                    index={index}
                    value={pathValue}
                    disabled={disabled || listDragging}
                    editing={editingIndex === index && !listDragging}
                    onBeginEdit={() => setEditingIndex(index)}
                    onEndEdit={() => {
                      setEditingIndex((cur) => (cur === index ? null : cur));
                    }}
                    onChange={(next) => updatePathAt(index, next)}
                    onKeyDown={(e) => onRowKeyDown(index, e)}
                  />
                </div>
                <div className="clip-item-file-path-row-actions" role="group" aria-label={`路径 ${index + 1} 操作`}>
                  <button
                    type="button"
                    className="clip-item-file-path-row-btn clip-item-file-path-row-btn-remove"
                    disabled={disabled}
                    onClick={() => removePathAt(index)}
                    aria-label="移除"
                    title="从列表移除"
                  >
                    ×
                  </button>
                </div>
              </div>
            );
          })
        )}
      </div>

      <p className="clip-item-editor-muted clip-item-file-path-list-hint">
        拖拽左侧手柄排序；直接编辑路径；Enter 添加下一行；Alt+↑/↓ 也可调整顺序。仅修改本条记录，不会移动或删除磁盘文件。
      </p>
    </div>
  );
}
