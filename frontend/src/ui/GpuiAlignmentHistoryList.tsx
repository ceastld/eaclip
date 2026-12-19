import type fixture from "../../../ui-design/clip-main.fixture.json";
import { useContext, useRef, type CSSProperties, type MouseEvent } from "react";
import fixtureData from "../../../ui-design/clip-main.fixture.json";
import { NextIcon, type NextIconName } from "./GpuiAlignmentNextStage";
import "./GpuiAlignmentHistoryList.css";
import { LAN_DESIGN_CLIP_MIME } from "./GpuiAlignmentLanStage";
import { keyboardPasteIndexWidth, KeyboardPasteIndexContext, KeyboardPasteIndexPreview } from "./KeyboardPasteIndexPreview";
import { syncSourcePreviewIcon } from "./syncSourcePreview";
import { formatListImageMetaLine } from "./clipListRowDisplay";
import { ClipHistoryMarker } from "./ClipHistoryMarker";
import { useSearchParams } from "react-router-dom";

type HistoryItem = Omit<(typeof fixture.items)[number], "filePaths"> & { filePaths: string[]; subIndex: number };

export type GpuiAlignmentHistoryListProps = {
  items: HistoryItem[];
  selectedId?: string;
  onSelected: (id: string, event?: MouseEvent<HTMLLIElement>, plainPointerGesture?: boolean) => void;
  onEdit?: (id: string) => void;
  previewState: "ready" | "empty" | "loading" | "error";
  search: boolean;
  assetUrl: (name: string) => string;
  draggableItems?: boolean;
};

// A fixed clock keeps the design fixture deterministic, including its stress
// copies. No current clipboard data or application icons are requested here.
const fixtureNow = Math.max(...fixtureData.items.map((item) => Date.parse(item.createTime)));

function fixtureTime(createTime: string): string {
  const minutes = Math.max(0, Math.floor((fixtureNow - Date.parse(createTime)) / 60_000));
  return minutes === 0 ? "刚刚" : `${minutes} 分钟前`;
}

function itemKindLabel(item: HistoryItem): string {
  if (item.kind === "ImageClipItem") return "图片";
  if (item.kind === "FileClipItem") return "文件";
  return item.kind === "HtmlClipItem" ? "富文本" : "文本";
}

/** Current GPUI standard slot: rounded cards with a separate metadata header. */
export function GpuiAlignmentHistoryList({
  items, selectedId, onSelected, onEdit, previewState, search, assetUrl, draggableItems = false
}: GpuiAlignmentHistoryListProps): JSX.Element {
  const dragRelease = useRef(false);
  const indexPreview = useContext(KeyboardPasteIndexContext);
  const plainPointerDown = useRef(false);
  const plainPointerUp = useRef(false);
  const showItems = previewState === "ready";
  const [params] = useSearchParams();
  const english = params.get("lang") === "en";
  const selectedIndex = items.findIndex((item) => item.id === selectedId);
  const emptyText = previewState === "loading" ? "加载中…"
    : previewState === "error" ? "错误：固定的设计验证错误样例"
    : search ? "没有匹配的剪贴板记录" : "暂无剪贴板记录";

  return (
    <ul className="gpui-align-list gpui-standard-list" role="listbox" aria-label="固定剪贴板样例"
      aria-busy={previewState === "loading"}>
      {showItems && items.map((item, index) => {
        const selected = item.id === selectedId;
        const kindLabel = itemKindLabel(item);
        const syncSourceIcon = syncSourcePreviewIcon(item.sourceProcessName);
        const thumbnail = item.thumbnail;
        const statistic = thumbnail
          ? formatListImageMetaLine({ w: thumbnail.width, h: thumbnail.height }, undefined)
          : item.kind === "FileClipItem" ? `${item.filePaths.length} ${english ? "files" : "个文件"}`
          : `${[...item.text].length} ${english ? "chars" : "字符"}`;
        const actions: readonly [NextIconName, string][] = [
          ["paste", "粘贴"], ["edit", "编辑"], ["pin-top", item.isTop ? "取消置顶" : "置顶"],
          ["star", "收藏"], ["delete", "删除"]
        ];

        return (
          <li key={item.id} role="option" aria-selected={selected}
            aria-label={`${kindLabel}，${item.text || item.filePaths.join("、")}`}
            className={`gpui-standard-row${selected ? " is-selected" : ""}${item.isTop ? " is-pinned" : ""}`}
            style={indexPreview ? { "--gpui-row-index-width": `${keyboardPasteIndexWidth(index)}px` } as CSSProperties : undefined}
            tabIndex={selected || (selectedIndex < 0 && index === 0) ? 0 : -1}
            data-fixture-id={item.id} title={item.text}
            draggable={draggableItems}
            onPointerDown={(event) => {
              dragRelease.current = false;
              plainPointerDown.current = event.pointerType === "mouse" && event.button === 0
                && !event.ctrlKey && !event.shiftKey && !event.altKey && !event.metaKey;
              plainPointerUp.current = false;
            }}
            onPointerUp={(event) => {
              plainPointerUp.current = event.pointerType === "mouse" && event.button === 0
                && !event.ctrlKey && !event.shiftKey && !event.altKey && !event.metaKey;
            }}
            onPointerCancel={() => { plainPointerDown.current = false; plainPointerUp.current = false; }}
            onDragStart={draggableItems ? (event) => {
              if ((event.target as HTMLElement).closest("button")) { event.preventDefault(); return; }
              dragRelease.current = true;
              event.dataTransfer.effectAllowed = "copy";
              event.dataTransfer.setData(LAN_DESIGN_CLIP_MIME, item.id);
            } : undefined}
            onClick={(event) => {
              const plainGesture = plainPointerDown.current && plainPointerUp.current;
              plainPointerDown.current = false;
              plainPointerUp.current = false;
              // A drag release can be followed by a click. Only a new pointer
              // gesture clears this guard, so it cannot send the item twice.
              if (dragRelease.current) { event.preventDefault(); event.stopPropagation(); return; }
              onSelected(item.id, event, plainGesture);
            }}
            onKeyDown={(event) => {
              if (event.target !== event.currentTarget) return;
              if (event.key === "Enter" || event.key === " ") {
                event.preventDefault();
                onSelected(item.id);
                return;
              }
              const target = event.key === "ArrowDown" ? Math.min(index + 1, items.length - 1)
                : event.key === "ArrowUp" ? Math.max(index - 1, 0)
                : event.key === "Home" ? 0 : event.key === "End" ? items.length - 1 : -1;
              if (target < 0) return;
              event.preventDefault();
              onSelected(items[target].id);
              const options = event.currentTarget.parentElement?.querySelectorAll<HTMLElement>(".gpui-standard-row");
              options?.[target]?.focus();
            }}>
            <ClipHistoryMarker item={item} fixtureNow={fixtureNow} />
            <div className="gpui-standard-header">
              <div className="gpui-standard-metadata">
                {!indexPreview && <span className="gpui-standard-index">{index + 1}</span>}
                {syncSourceIcon && <span className="gpui-standard-sync-source" role="img"
                  data-sync-source={syncSourceIcon} title="设备同步" aria-label="设备同步">
                  <NextIcon name={syncSourceIcon} />
                </span>}
                <time dateTime={item.createTime} title={item.createTime}>{fixtureTime(item.createTime)}</time>
              </div>
              <div className="gpui-standard-actions" aria-label="条目操作">
                {actions.map(([icon, label]) => <button key={icon} type="button" aria-label={label}
                  className={icon === "delete" ? "is-danger" : undefined}
                  title={`${label}（设计样例）`} onClick={(event) => { event.stopPropagation(); if (icon === "edit") onEdit?.(item.id); }}>
                  <NextIcon name={icon} />
                </button>)}
              </div>
            </div>

            {indexPreview && <KeyboardPasteIndexPreview index={index} />}

            <div className="gpui-standard-content">
              {item.kind === "ImageClipItem" && item.thumbnail
                ? <img className="gpui-standard-thumbnail" src={assetUrl(item.thumbnail.asset)}
                    alt={item.thumbnail.label} width={item.thumbnail.width} height={item.thumbnail.height} draggable={false} />
                : item.kind === "FileClipItem"
                  ? <div className="gpui-standard-files">{item.filePaths.map((path) =>
                      <span key={path} className="gpui-standard-file" title={path}>
                        <NextIcon name="file" /><span>{path.split(/[\\/]/).pop()}</span>
                      </span>)}</div>
                  : <div className="gpui-standard-text">{item.text}</div>}
              <small className="gpui-standard-statistic">{statistic}</small>
            </div>
          </li>
        );
      })}
      {(!showItems || items.length === 0) && <li className={`gpui-standard-empty${previewState === "error" ? " is-error" : ""}`}
        role="presentation">{emptyText}</li>}
    </ul>
  );
}
