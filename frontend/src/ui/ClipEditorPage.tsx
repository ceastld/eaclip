import { useCallback, useEffect, useMemo, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { clipApi } from "../core/apiClient";
import { getClipKindDisplayLabel } from "../core/clipKindUi";
import type { ClipItemDto } from "../core/apiClient";
import { ClipEditorMain } from "./ClipEditorMain";

const listDebounceMs = 220;
const listTake = 120;

function isImageClipKind(kind: string): boolean {
  return kind === "ImageClipItem" || kind.endsWith(".ImageClipItem");
}

/** Last path segment for long absolute paths shown in legacy payloads. */
function fileNameOnly(pathOrName: string): string {
  const s = pathOrName.trim().replace(/\\/g, "/");
  if (!s) {
    return "";
  }
  const i = s.lastIndexOf("/");
  return i >= 0 ? s.slice(i + 1) : s;
}

function looksLikeWindowsOrUncPath(s: string): boolean {
  return /^[a-zA-Z]:[/\\]/.test(s) || s.startsWith("\\\\") || s.startsWith("//");
}

/** Primary line for sidebar: prefer API displayText/title; shorten obvious file paths for images. */
function clipEditorListLabel(item: ClipItemDto): string {
  const fromApi = (item.displayText || item.title || item.summary || "").trim();
  if (!fromApi) {
    return item.id;
  }
  if (isImageClipKind(item.kind) && looksLikeWindowsOrUncPath(fromApi)) {
    return fileNameOnly(fromApi) || fromApi;
  }
  return fromApi;
}

export function ClipEditorPage(): JSX.Element {
  const [searchParams, setSearchParams] = useSearchParams();
  const idFromUrl = searchParams.get("id");
  const [query, setQuery] = useState("");
  const [debouncedQuery, setDebouncedQuery] = useState("");
  const [items, setItems] = useState<ClipItemDto[]>([]);
  const [listError, setListError] = useState("");
  const [listLoading, setListLoading] = useState(false);

  const selectedId = idFromUrl;

  useEffect(() => {
    const t = window.setTimeout(() => setDebouncedQuery(query), listDebounceMs);
    return () => window.clearTimeout(t);
  }, [query]);

  const reloadList = useCallback(async (): Promise<void> => {
    try {
      setListError("");
      setListLoading(true);
      const page = await clipApi.list(debouncedQuery, "all", 0, listTake);
      setItems(page.items ?? []);
    } catch (err) {
      setListError((err as Error).message);
      setItems([]);
    } finally {
      setListLoading(false);
    }
  }, [debouncedQuery]);

  useEffect(() => {
    void reloadList();
  }, [reloadList]);

  const selectItem = useCallback(
    (id: string): void => {
      setSearchParams({ id });
    },
    [setSearchParams]
  );

  const clearSelection = useCallback((): void => {
    setSearchParams({});
  }, [setSearchParams]);

  const activeId = useMemo(() => selectedId?.trim() || null, [selectedId]);

  const listPageEmpty = (
    <div className="clip-editor-empty">
      <p className="clip-editor-empty-title">未选择项目</p>
      <p className="clip-editor-empty-desc">
        点击左侧一条记录开始编辑；也可用 URL 参数 <code>?id=</code> 指定条目。
      </p>
    </div>
  );

  return (
    <div className="app clip-editor-page">
      <div className="clip-editor-layout">
        <aside className="clip-editor-sidebar" aria-label="剪贴列表" aria-busy={listLoading || undefined}>
          <div className="clip-editor-sidebar-head">
            <input
              type="search"
              className="clip-editor-search"
              placeholder="搜索…"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              aria-label="搜索剪贴项"
            />
            {listError ? <span className="clip-editor-list-error">{listError}</span> : null}
          </div>
          <ul className="clip-editor-list" role="listbox" aria-label="选择要编辑的项">
            {items.map((item) => {
              const isActive = activeId === item.id;
              const line = clipEditorListLabel(item);
              const showThumb = isImageClipKind(item.kind);
              const thumbSrc = showThumb
                ? `${clipApi.imageUrl(item.id)}?t=${encodeURIComponent(item.createTime)}`
                : "";
              const kindShort = getClipKindDisplayLabel(item.kind);
              return (
                <li key={item.id} role="option" aria-selected={isActive}>
                  <button
                    type="button"
                    className={isActive ? "clip-editor-list-item is-active" : "clip-editor-list-item"}
                    onClick={() => selectItem(item.id)}
                  >
                    {showThumb ? (
                      <img
                        className="clip-editor-list-thumb"
                        src={thumbSrc}
                        alt={line}
                        loading="lazy"
                        decoding="async"
                        draggable={false}
                      />
                    ) : null}
                    <span className="clip-editor-list-line" title={line}>
                      {line}
                    </span>
                    <span className="clip-editor-list-kind">{showThumb ? "Image" : kindShort}</span>
                  </button>
                </li>
              );
            })}
          </ul>
        </aside>
        <ClipEditorMain
          itemId={activeId}
          onClose={clearSelection}
          onSaved={() => void reloadList()}
          persistAfterSave
          enableEscapeClose
          emptyContent={listPageEmpty}
        />
      </div>
    </div>
  );
}
