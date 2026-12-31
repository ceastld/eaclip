import type { MouseEvent } from "react";
import type { FavorItemDto } from "../core/apiClient";
import { clipApi } from "../core/apiClient";
import { getClipImageDpiCompensationZoomStyle } from "../core/clipRasterDisplayScale";
import type { ClipListItemHoverPrimaryAction } from "../core/clipListExecuteModeOptions";
import { getClipKindDisplayLabel, isTextLikeClipKind } from "../core/clipKindUi";
import { isLocalImageFilePath } from "../core/localImagePath";
import { ClipListFileChipIcon } from "./ClipListFileChipIcon";
import { IconControl } from "./IconControl";
import { ClipListLocalImagePreview } from "./ClipListLocalImagePreview";
import { ImRichMixedPreview } from "./ImRichMixedPreview";
import {
  displayFavoriteTitle,
  getMeaningfulSummary,
  mapKindToCategory,
  parseFavoriteFileListPathsFromSummary
} from "./favoritesItemUtils";
import {
  formatNaturalTime,
  getPathFileName,
  normalizeClipListDisplayText
} from "./clipListRowDisplay";
import { FavoriteListItemHoverActions } from "./FavoriteListItemHoverActions";
import { renderHighlightedTextWithLinks } from "./clipInlineLinkRender";
import { ClipListItemFaIcon, faLightFolder } from "./clipListItemFaIcons";

const fileChipPreviewLimit = 8;

export type FavoriteListItemRowProps = {
  item: FavorItemDto;
  index: number;
  active: boolean;
  clipListImagePreviewMaxHeightPx: number;
  showProcess?: boolean;
  showTime?: boolean;
  primaryAction: ClipListItemHoverPrimaryAction;
  onClick: (index: number, event: MouseEvent<HTMLLIElement>) => void;
  onDoubleClick: (index: number, event: MouseEvent<HTMLLIElement>) => void;
  onContextMenu: (index: number, event: MouseEvent<HTMLLIElement>) => void;
  onPrimaryAction: (id: string) => void;
  onEdit: (id: string) => void;
  onDelete: (id: string) => void;
  onOpenShellPath: (path: string) => void;
};

function favorKindToClipKind(kind: string): string {
  const lower = (kind || "").toLowerCase();
  if (lower.includes("image")) {
    return "ImageClipItem";
  }
  if (lower.includes("file") || lower.includes("directory")) {
    return "FileClipItem";
  }
  if (lower.includes("qqrichtext")) {
    return "QQRichTextItem";
  }
  if (lower.includes("html")) {
    return "HtmlClipItem";
  }
  if (lower.includes("text")) {
    return "TextClipItem";
  }
  return kind;
}

export function FavoriteListItemRow(props: FavoriteListItemRowProps): JSX.Element {
  const {
    item,
    index,
    active,
    clipListImagePreviewMaxHeightPx,
    showProcess = true,
    showTime = true,
    primaryAction,
    onClick,
    onDoubleClick,
    onContextMenu,
    onPrimaryAction,
    onEdit,
    onDelete,
    onOpenShellPath
  } = props;

  const clipKind = favorKindToClipKind(item.kind);
  const isFolder = item.isFolder;
  const isActionItem = !isFolder && /^(QuickerAction|ActionClipItem)$/i.test(clipKind);
  const isFileItem = !isFolder && (clipKind === "FileClipItem" || mapKindToCategory(item) === "file");
  const isImageItem = !isFolder && clipKind === "ImageClipItem";
  const imRichSegments = item.imRichSegments ?? [];
  const isImRichItem = !isFolder && imRichSegments.length > 0;
  const displayText = normalizeClipListDisplayText(
    displayFavoriteTitle(item) || getMeaningfulSummary(item) || item.summary || ""
  );
  const summaryNormalized = normalizeClipListDisplayText(getMeaningfulSummary(item));
  const secondaryText = summaryNormalized && summaryNormalized !== displayText ? summaryNormalized : "";
  const filePathsFromApi = (item.filePaths ?? []).map((x) => x.trim()).filter(Boolean);
  const filePaths =
    filePathsFromApi.length > 0 ? filePathsFromApi : parseFavoriteFileListPathsFromSummary(item);
  const fileDisplayEntries = filePaths.map((path) => ({
    path,
    name: getPathFileName(path),
    exists: true as boolean | undefined
  }));
  const filePreviewEntries = fileDisplayEntries.slice(0, fileChipPreviewLimit);
  const hasFileOverflow = fileDisplayEntries.length > filePreviewEntries.length;
  const useFileWrapLayout = isFileItem && fileDisplayEntries.length > 0;
  const singleImageFileEntry =
    isFileItem &&
    fileDisplayEntries.length === 1 &&
    fileDisplayEntries[0].exists !== false &&
    isLocalImageFilePath(fileDisplayEntries[0].path)
      ? fileDisplayEntries[0]
      : null;
  const showListImagePreview = isImageItem || singleImageFileEntry != null;
  const listImagePreviewKey = item.id;
  const textCharCount = item.textLength ?? [...displayText].length;
  const fileCountStat = item.fileCount || filePaths.length || 1;
  const kindLabel = getClipKindDisplayLabel(clipKind);
  const kindBadgeLabel = isFolder
    ? `${item.childrenCount} 项`
    : isTextLikeClipKind(clipKind)
      ? `${textCharCount} 字符`
      : isFileItem
        ? `${fileCountStat} 个文件`
        : kindLabel;
  const showKindFloatBadge =
    isFolder ||
    isTextLikeClipKind(clipKind) ||
    (isFileItem && !showListImagePreview);
  const naturalCreateTime = formatNaturalTime(item.updateTime || item.createTime);
  const sourceProcessName = (item.sourceProcessName || "").trim();
  const tooltipFullText =
    isFileItem && fileDisplayEntries.length > 0
      ? fileDisplayEntries.map((entry) => entry.path).join("\n")
      : displayText || summaryNormalized;

  const renderLinkedText = (text: string): JSX.Element[] => {
    if (!text) {
      return [];
    }
    return renderHighlightedTextWithLinks(text, onOpenShellPath);
  };

  return (
    <li
      role="option"
      aria-selected={active}
      data-fav-row-index={index}
      className={`item ${active ? "item-active" : ""} ${isFolder ? "item-folder" : ""}`}
      onClick={(event) => onClick(index, event)}
      onDoubleClick={(event) => onDoubleClick(index, event)}
      onContextMenu={(event) => onContextMenu(index, event)}
      title={tooltipFullText}
    >
      <div className="item-header">
        <div className="item-title-wrap">
          <span className="item-index">{index + 1}</span>
          {isFolder ? (
            <span className="kind kind-folder-icon" aria-hidden>
              <ClipListItemFaIcon glyph={faLightFolder} className="category-tab-icon" />
            </span>
          ) : isActionItem ? (
            <IconControl file={item.actionIcon ?? undefined} kind="QuickerAction" size={16} />
          ) : null}
          {showProcess && !!sourceProcessName && <span className="kind kind-process">{sourceProcessName}</span>}
          {showTime && !!naturalCreateTime && (
            <span className="item-time" title={item.updateTime || item.createTime}>
              {naturalCreateTime}
            </span>
          )}
        </div>
        <div className="item-header-right">
          <FavoriteListItemHoverActions
            itemId={item.id}
            isFolder={isFolder}
            primaryAction={primaryAction}
            onPrimaryAction={onPrimaryAction}
            onEdit={onEdit}
            onDelete={onDelete}
          />
        </div>
      </div>
      <div
        className={`item-main${showListImagePreview ? " item-main--image" : ""}${
          singleImageFileEntry ? " item-main--image-file" : ""
        }`}
      >
        {isFolder ? (
          <div className="item-title primary-text" title={tooltipFullText}>
            {renderLinkedText(displayText || "收藏夹")}
          </div>
        ) : isFileItem ? (
          <>
            {singleImageFileEntry ? (
              <div className="item-image-file-block">
                <ClipListLocalImagePreview
                  previewKey={listImagePreviewKey}
                  imageSrc={clipApi.localImageUrl(singleImageFileEntry.path)}
                  alt={singleImageFileEntry.name || displayText || "image preview"}
                  maxHeightPx={clipListImagePreviewMaxHeightPx}
                  displaySize={undefined}
                  zoomStyle={getClipImageDpiCompensationZoomStyle() ?? undefined}
                  onImageLoaded={() => undefined}
                  onMouseEnterPreview={() => undefined}
                  onMouseLeavePreview={() => undefined}
                />
                <div className="item-file-image-footer" title={singleImageFileEntry.path}>
                  <span className="item-file-image-footer-name">{singleImageFileEntry.name}</span>
                  <button
                    type="button"
                    className="item-file-open-link"
                    aria-label={`打开 ${singleImageFileEntry.name}`}
                    title="在资源管理器或默认应用中打开"
                    onClick={(e) => {
                      e.stopPropagation();
                      onOpenShellPath(singleImageFileEntry.path);
                    }}
                  >
                    打开
                  </button>
                </div>
              </div>
            ) : useFileWrapLayout ? (
              <div className="item-title primary-text item-file-primary item-file-primary-wrap" title={tooltipFullText}>
                <div className="item-file-wrap">
                  {filePreviewEntries.map((entry) => (
                    <div key={entry.path} className="item-file-chip" title={entry.path}>
                      <ClipListFileChipIcon path={entry.path} exists={entry.exists !== false} />
                      <span className="item-file-chip-name">{entry.name}</span>
                      <button
                        type="button"
                        className="item-file-open-link"
                        aria-label={`打开 ${entry.name}`}
                        title="在资源管理器或默认应用中打开"
                        onClick={(e) => {
                          e.stopPropagation();
                          onOpenShellPath(entry.path);
                        }}
                      >
                        打开
                      </button>
                    </div>
                  ))}
                  {hasFileOverflow && (
                    <span
                      className="item-file-chip item-file-chip-ellipsis"
                      title={`还有 ${fileDisplayEntries.length - filePreviewEntries.length} 个文件`}
                    >
                      ...
                    </span>
                  )}
                </div>
              </div>
            ) : (
              <div className="item-title primary-text item-file-primary" title={tooltipFullText}>
                {renderLinkedText(displayText || fileDisplayEntries[0]?.name || "")}
              </div>
            )}
          </>
        ) : isImageItem ? (
          <ClipListLocalImagePreview
            previewKey={listImagePreviewKey}
            imageSrc={clipApi.favoriteImageUrl(item.id)}
            alt={displayText || "image preview"}
            maxHeightPx={clipListImagePreviewMaxHeightPx}
            displaySize={undefined}
            zoomStyle={getClipImageDpiCompensationZoomStyle() ?? undefined}
            onImageLoaded={() => undefined}
            onMouseEnterPreview={() => undefined}
            onMouseLeavePreview={() => undefined}
          />
        ) : (
          <>
            {isImRichItem ? (
              <ImRichMixedPreview
                segments={imRichSegments}
                compact
              />
            ) : null}
            <div
              className={`item-title primary-text${isImRichItem ? " item-title--im-rich" : ""}`}
              title={tooltipFullText}
            >
              {!isImRichItem ? renderLinkedText(displayText) : null}
            </div>
            {!!secondaryText && (
              <div className="summary-text" title={summaryNormalized}>
                {renderLinkedText(secondaryText)}
              </div>
            )}
          </>
        )}
        {showKindFloatBadge ? (
          <span className="kind kind--item-float">{kindBadgeLabel}</span>
        ) : null}
      </div>
    </li>
  );
}
