import { useCallback, useMemo, useState } from "react";
import type { FavorItemDetailDto } from "../core/apiClient";
import { favoriteEditorDevSamples } from "./favoriteEditorDevSamples";
import { FavoriteItemEditorPanel } from "./FavoriteItemEditorPanel";

export function FavoriteEditorsDevPage(): JSX.Element {
  const [activeKey, setActiveKey] = useState(favoriteEditorDevSamples[0]?.key ?? "text");
  const [previewByKey, setPreviewByKey] = useState<Record<string, FavorItemDetailDto>>(() => {
    const map: Record<string, FavorItemDetailDto> = {};
    for (const sample of favoriteEditorDevSamples) {
      map[sample.key] = sample.detail;
    }
    return map;
  });

  const activeSample = useMemo(
    () => favoriteEditorDevSamples.find((s) => s.key === activeKey) ?? favoriteEditorDevSamples[0],
    [activeKey]
  );

  const previewDetail = activeSample ? previewByKey[activeSample.key] ?? activeSample.detail : null;

  const onPreviewDetailChange = useCallback(
    (detail: FavorItemDetailDto): void => {
      if (!activeSample) {
        return;
      }
      setPreviewByKey((prev) => ({ ...prev, [activeSample.key]: detail }));
    },
    [activeSample]
  );

  const resetSample = useCallback((): void => {
    if (!activeSample) {
      return;
    }
    setPreviewByKey((prev) => ({ ...prev, [activeSample.key]: activeSample.detail }));
  }, [activeSample]);

  return (
    <div className="app favorite-editors-dev-page">
      <div className="favorite-editors-dev-layout">
        <aside className="favorite-editors-dev-sidebar" aria-label="编辑器类型">
          <div className="favorite-editors-dev-sidebar-head">
            <h1 className="favorite-editors-dev-title">收藏编辑器 Dev</h1>
            <p className="favorite-editors-dev-desc">
              无需后端数据，快速预览各类型收藏编辑 UI。保存仅更新本页内存状态。
            </p>
          </div>
          <ul className="favorite-editors-dev-list" role="listbox" aria-label="选择编辑器类型">
            {favoriteEditorDevSamples.map((sample) => {
              const isActive = sample.key === activeKey;
              return (
                <li key={sample.key} role="option" aria-selected={isActive}>
                  <button
                    type="button"
                    className={
                      isActive
                        ? "favorite-editors-dev-list-item is-active"
                        : "favorite-editors-dev-list-item"
                    }
                    onClick={() => setActiveKey(sample.key)}
                  >
                    <span className="favorite-editors-dev-list-label">{sample.label}</span>
                    <span className="favorite-editors-dev-list-kind">{sample.detail.kind}</span>
                  </button>
                </li>
              );
            })}
          </ul>
          <div className="favorite-editors-dev-sidebar-actions">
            <button type="button" className="clip-item-editor-btn" onClick={resetSample}>
              重置当前样例
            </button>
          </div>
        </aside>

        <section className="favorite-editors-dev-main" aria-label="编辑器预览">
          {previewDetail ? (
            <FavoriteItemEditorPanel
              previewDetail={previewDetail}
              onPreviewDetailChange={onPreviewDetailChange}
              onClose={() => undefined}
              previewMode
              persistAfterSave
            />
          ) : null}
        </section>
      </div>
    </div>
  );
}
