import { useCallback, useEffect, useMemo, useState } from "react";
import type { JSX } from "react";
import { clipApi } from "../core/apiClient";
import {
  folderBasename,
  isFileMenuSeparatorLine,
  joinFileMenuPathLines,
  moveFileMenuLine,
  parseFileMenuPathLines,
  pathsEqualIgnoreCase
} from "../core/fileMenuPaths";
import { getApiBase } from "../core/localBackendEndpoint";
import { IconControl } from "./IconControl";

type OpenedPayload = {
  lines?: string[];
  paths?: string[];
  openedFolders?: string[];
};

async function fetchOpenedFolders(): Promise<string[]> {
  const response = await fetch(`${getApiBase()}/file-menu/custom-paths`, {
    headers: { Accept: "application/json" }
  });
  if (!response.ok) {
    return [];
  }
  const data = (await response.json()) as OpenedPayload;
  return data.openedFolders ?? [];
}

export type FileMenuPathsEditorProps = {
  value: string;
  onChange: (value: string) => void;
  ariaLabel: string;
  stretchClass?: string;
  /** Compact layout for Super Hub floating panel. */
  density?: "settings" | "compact";
  disabled?: boolean;
  onStatus?: (message: string) => void;
};

/** Shared list editor for FileMenuConfig.Files (settings + Super Hub). */
export function FileMenuPathsEditor(props: FileMenuPathsEditorProps): JSX.Element {
  const {
    value,
    onChange,
    ariaLabel,
    stretchClass = "",
    density = "settings",
    disabled = false,
    onStatus
  } = props;

  const lines = useMemo(() => parseFileMenuPathLines(value), [value]);
  const [opened, setOpened] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);

  const reloadOpened = useCallback(async () => {
    try {
      setOpened(await fetchOpenedFolders());
    } catch {
      setOpened([]);
    }
  }, []);

  useEffect(() => {
    void reloadOpened();
  }, [reloadOpened]);

  const commit = useCallback(
    (next: string[]) => {
      onChange(joinFileMenuPathLines(next));
    },
    [onChange]
  );

  const rootClass = [
    "file-menu-paths-editor",
    density === "compact" ? "file-menu-paths-editor--compact" : "",
    stretchClass
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <div className={rootClass} role="group" aria-label={ariaLabel}>
      <div className="file-menu-paths-editor__actions">
        <button
          type="button"
          className="file-menu-paths-editor__btn"
          disabled={disabled || busy}
          onClick={() => {
            setBusy(true);
            void clipApi
              .pickFolder(null)
              .then((res) => {
                if (res.cancelled || !res.path) {
                  return;
                }
                const path = res.path.trim();
                if (lines.some((l) => !isFileMenuSeparatorLine(l) && pathsEqualIgnoreCase(l, path))) {
                  onStatus?.("已在列表中");
                  return;
                }
                commit([...lines, path]);
                onStatus?.("已添加文件夹");
              })
              .catch((err) => onStatus?.((err as Error).message || "选择文件夹失败"))
              .finally(() => setBusy(false));
          }}
        >
          <IconControl file="fa:Light_FolderPlus" size={12} />
          选择文件夹…
        </button>
        <button
          type="button"
          className="file-menu-paths-editor__btn"
          disabled={disabled || busy}
          onClick={() => commit([...lines, "---"])}
        >
          插入分割线
        </button>
        <button
          type="button"
          className="file-menu-paths-editor__btn file-menu-paths-editor__btn--ghost"
          disabled={disabled || busy}
          title="刷新已打开的文件夹"
          onClick={() => {
            setBusy(true);
            void reloadOpened().finally(() => setBusy(false));
          }}
        >
          刷新
        </button>
      </div>

      {opened.length > 0 ? (
        <div className="file-menu-paths-editor__section">
          <div className="file-menu-paths-editor__section-title">已打开的文件夹</div>
          <ul className="file-menu-paths-editor__list">
            {opened.map((p) => {
              const inList = lines.some((l) => !isFileMenuSeparatorLine(l) && pathsEqualIgnoreCase(l, p));
              return (
                <li key={p} className="file-menu-paths-editor__row" title={p}>
                  <span className="file-menu-paths-editor__label">{folderBasename(p)}</span>
                  <button
                    type="button"
                    className="file-menu-paths-editor__icon-btn"
                    disabled={disabled || busy || inList}
                    title={inList ? "已在列表中" : "添加"}
                    onClick={() => {
                      if (inList) {
                        return;
                      }
                      commit([...lines, p]);
                    }}
                  >
                    {inList ? "✓" : "+"}
                  </button>
                </li>
              );
            })}
          </ul>
        </div>
      ) : null}

      <div className="file-menu-paths-editor__section">
        <div className="file-menu-paths-editor__section-title">当前列表 ({lines.length})</div>
        {lines.length === 0 ? (
          <div className="file-menu-paths-editor__empty">暂无自定义目录</div>
        ) : (
          <ul className="file-menu-paths-editor__list">
            {lines.map((line, index) => {
              const sep = isFileMenuSeparatorLine(line);
              return (
                <li
                  key={`${index}:${line}`}
                  className={[
                    "file-menu-paths-editor__row",
                    sep ? "file-menu-paths-editor__row--sep" : ""
                  ]
                    .filter(Boolean)
                    .join(" ")}
                  title={sep ? "分割线" : line}
                >
                  <span className="file-menu-paths-editor__label">
                    {sep ? "—— 分割线 ——" : folderBasename(line)}
                  </span>
                  <span className="file-menu-paths-editor__row-actions">
                    <button
                      type="button"
                      className="file-menu-paths-editor__icon-btn"
                      disabled={disabled || busy || index === 0}
                      title="上移"
                      onClick={() => commit(moveFileMenuLine(lines, index, -1))}
                    >
                      ↑
                    </button>
                    <button
                      type="button"
                      className="file-menu-paths-editor__icon-btn"
                      disabled={disabled || busy || index >= lines.length - 1}
                      title="下移"
                      onClick={() => commit(moveFileMenuLine(lines, index, 1))}
                    >
                      ↓
                    </button>
                    <button
                      type="button"
                      className="file-menu-paths-editor__icon-btn file-menu-paths-editor__icon-btn--danger"
                      disabled={disabled || busy}
                      title="移除"
                      onClick={() => {
                        const next = lines.filter((_, i) => i !== index);
                        commit(next);
                      }}
                    >
                      ×
                    </button>
                  </span>
                </li>
              );
            })}
          </ul>
        )}
      </div>
    </div>
  );
}
