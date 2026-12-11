import { useEffect, useId, useRef, useState, type JSX } from "react";
import type { ClipFilterItemDto } from "../core/apiClient";
import {
  CLIP_FILTER_TYPE_OPTIONS,
  changeClipFilterTabType,
  cloneDefaultClipFilterTabs,
  createClipFilterTab,
  getClipFilterTabDisplayName,
  parseClipFilterTabs,
  resolveClipFilterTypeOption,
  serializeClipFilterTabs
} from "../core/clipFilterTabs";
import { ClipListItemFaIcon, faLightThLarge } from "./clipListItemFaIcons";

export type SettingsFilterTabsEditorProps = {
  value: string;
  onChange: (value: string) => void;
  ariaLabel: string;
};

type FilterTabsUndo = { tabs: ClipFilterItemDto[]; message: string };

function moveTab(tabs: ClipFilterItemDto[], index: number, delta: number): ClipFilterItemDto[] {
  const next = [...tabs];
  const target = index + delta;
  if (target < 0 || target >= next.length) {
    return tabs;
  }
  const [row] = next.splice(index, 1);
  if (!row) {
    return tabs;
  }
  next.splice(target, 0, row);
  return next;
}

export function SettingsFilterTabsEditor(props: SettingsFilterTabsEditorProps): JSX.Element {
  const { value, onChange, ariaLabel } = props;
  const tabs = parseClipFilterTabs(value);
  const descriptionId = useId();
  const dragIndex = useRef<number | null>(null);
  const latestEmittedValue = useRef(value);
  const [dropIndex, setDropIndex] = useState<number | null>(null);
  const [undo, setUndo] = useState<FilterTabsUndo | null>(null);

  useEffect(() => {
    if (value !== latestEmittedValue.current) {
      setUndo(null);
      dragIndex.current = null;
      setDropIndex(null);
    }
    latestEmittedValue.current = value;
  }, [value]);

  const commit = (next: ClipFilterItemDto[], undoState: FilterTabsUndo | null = null): void => {
    const serialized = serializeClipFilterTabs(next.length > 0 ? next : cloneDefaultClipFilterTabs());
    latestEmittedValue.current = serialized;
    setUndo(undoState);
    onChange(serialized);
  };

  return (
    <div className="settings-filter-tabs-editor settings-control-stretch" aria-label={ariaLabel}>
      <div className="settings-filter-tabs-editor-preview" aria-label="分类栏预览">
        {tabs.map((tab, index) => (
          <span key={tab.id || index} title={getClipFilterTabDisplayName(tab)} aria-label={getClipFilterTabDisplayName(tab)}>
            {index === 0 && tab.type === "all"
              ? <ClipListItemFaIcon glyph={faLightThLarge} className="category-tab-icon" />
              : getClipFilterTabDisplayName(tab)}
          </span>
        ))}
      </div>
      <p id={descriptionId} className="settings-filter-tabs-editor-hint">
        名称留空时按类型自动显示；自定义名称会保留，清空即可恢复自动命名。拖动左侧手柄调整顺序。
      </p>
      <div className="settings-filter-tabs-editor-head" aria-hidden="true">
        <span>自定义名称（可选）</span>
        <span>类型</span>
      </div>
      <ul className="settings-filter-tabs-editor-list">
        {tabs.map((tab, index) => {
          const option = resolveClipFilterTypeOption(tab.type, tab.itemType);
          const displayName = getClipFilterTabDisplayName(tab);
          const automatic = !tab.displayName.trim();
          return (
            <li
              key={tab.id || `${tab.type}_${index}`}
              className={`settings-filter-tabs-editor-row${dropIndex === index ? " is-drop-target" : ""}`}
              onDragOver={(event) => {
                if (dragIndex.current == null) return;
                event.preventDefault();
                event.dataTransfer.dropEffect = "move";
                setDropIndex(index);
              }}
              onDrop={(event) => {
                if (dragIndex.current == null) return;
                event.preventDefault();
                commit(moveTab(tabs, dragIndex.current, index - dragIndex.current));
                dragIndex.current = null;
                setDropIndex(null);
              }}
            >
              <span
                className="settings-filter-tabs-editor-drag"
                draggable
                aria-hidden="true"
                title="拖动排序，也可在更多操作中上移或下移"
                onDragStart={(event) => {
                  dragIndex.current = index;
                  event.dataTransfer.effectAllowed = "move";
                  event.dataTransfer.setData("application/x-cliphost-filter-tab", tab.id || String(index));
                }}
                onDragEnd={() => {
                  dragIndex.current = null;
                  setDropIndex(null);
                }}
              >
                ⠿
              </span>
              <div className="settings-filter-tabs-editor-name-wrap">
                <input
                  type="text"
                  className="settings-filter-tabs-editor-name"
                  value={tab.displayName}
                  placeholder={option.defaultName}
                  aria-label={`自定义名称（可选） ${index + 1}`}
                  aria-describedby={descriptionId}
                  onChange={(e) => {
                    const displayName = e.target.value;
                    commit(tabs.map((x, i) => (i === index ? { ...x, displayName } : x)));
                  }}
                />
                {automatic && <span className="settings-filter-tabs-editor-auto" aria-hidden="true">自动</span>}
              </div>
              <select
                className="settings-filter-tabs-editor-type"
                value={option.type}
                aria-label={`分类类型 ${displayName}`}
                onChange={(e) => {
                  commit(tabs.map((x, i) => i === index ? changeClipFilterTabType(x, e.target.value) : x));
                }}
              >
                {CLIP_FILTER_TYPE_OPTIONS.map((item) => (
                  <option key={item.type} value={item.type}>
                    {item.label}
                  </option>
                ))}
              </select>
              <details
                className="settings-filter-tabs-editor-actions"
                onBlur={(event) => {
                  if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
                    event.currentTarget.open = false;
                  }
                }}
                onKeyDown={(event) => {
                  if (event.key === "Escape" && event.currentTarget.open) {
                    event.stopPropagation();
                    event.currentTarget.open = false;
                    event.currentTarget.querySelector("summary")?.focus();
                  }
                }}
              >
                <summary className="settings-filter-tabs-editor-icon-btn" aria-label={`更多操作 ${displayName}`} title="更多操作">
                  ⋯
                </summary>
                <div className="settings-filter-tabs-editor-menu">
                  <button
                    type="button"
                    disabled={index === 0}
                    onClick={(event) => {
                      event.currentTarget.closest("details")?.removeAttribute("open");
                      commit(moveTab(tabs, index, -1));
                    }}
                  >
                    上移
                  </button>
                  <button
                    type="button"
                    disabled={index === tabs.length - 1}
                    onClick={(event) => {
                      event.currentTarget.closest("details")?.removeAttribute("open");
                      commit(moveTab(tabs, index, 1));
                    }}
                  >
                    下移
                  </button>
                  <button
                    type="button"
                    className="settings-filter-tabs-editor-remove"
                    disabled={tabs.length <= 1}
                    onClick={() => {
                      commit(tabs.filter((_, i) => i !== index), { tabs, message: `已移除「${displayName}」` });
                    }}
                  >
                    移除分类
                  </button>
                </div>
              </details>
            </li>
          );
        })}
      </ul>
      <div className="settings-filter-tabs-editor-footer">
        <button type="button" className="clip-clear-dialog-btn" onClick={() => commit([...tabs, createClipFilterTab()])}>
          添加分类
        </button>
        <button type="button" className="clip-clear-dialog-btn" onClick={() => {
          commit(cloneDefaultClipFilterTabs(), { tabs, message: "已恢复默认分类" });
        }}>
          恢复默认
        </button>
      </div>
      {undo && (
        <div className="settings-filter-tabs-editor-undo" role="status">
          <span>{undo.message}</span>
          <button type="button" onClick={() => {
            commit(undo.tabs);
          }}>
            撤销
          </button>
        </div>
      )}
    </div>
  );
}
