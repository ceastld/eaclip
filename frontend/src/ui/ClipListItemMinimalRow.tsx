import type { DragEvent, MouseEvent, SyntheticEvent } from "react";
import type { ClipHighlightHitRange, ClipItemDto } from "../core/apiClient";
import { clipApi } from "../core/apiClient";
import type { ClipListHoverActionKey } from "../core/clipListAppearanceConfig";
import { getClipImageDpiCompensationZoomStyle } from "../core/clipRasterDisplayScale";
import type { ClipListItemHoverPrimaryAction } from "../core/clipListExecuteModeOptions";
import { isStepClipKind } from "../core/clipKindUi";
import { isLocalImageFilePath } from "../core/localImagePath";
import { ClipListFileChipIcon } from "./ClipListFileChipIcon";
import { ClipHistoryMarker } from "./ClipHistoryMarker";
import { ClipListItemHoverActions } from "./ClipListItemHoverActions";
import { ClipListLocalImagePreview } from "./ClipListLocalImagePreview";
import { ClipStepListPreview, hasStepPresentationContent } from "./ClipStepListPreview";
import { formatListImageMetaLine, formatNaturalTime } from "./clipListRowDisplay";
import { IconControl } from "./IconControl";

const fileChipPreviewLimit = 8;

type FileDisplayEntry = {
  path: string;
  name: string;
  exists?: boolean;
  sizeBytes?: number | null;
  sizeLabel?: string;
};

export type ClipListItemMinimalRowProps = {
  item: ClipItemDto;
  index: number;
  selected: boolean;
  active: boolean;
  tooltipFullText: string;
  highlightedText: string;
  highlightHitRanges?: readonly ClipHighlightHitRange[];
  filePrimary: string;
  fileDisplayEntries: FileDisplayEntry[];
  isFileItem: boolean;
  isImageItem: boolean;
  singleImageFileEntry: FileDisplayEntry | null;
  textLineImagePath: string;
  textLinePathMissing: boolean;
  listImagePreviewKey: string;
  clipListImagePreviewMaxHeightPx: number;
  imageDisplaySizes: Record<string, { dispW: number; dispH: number } | undefined>;
  imageNaturalByPath: Record<string, { w: number; h: number } | undefined>;
  showProcess?: boolean;
  showTime?: boolean;
  hoverActions?: readonly ClipListHoverActionKey[];
  primaryAction: ClipListItemHoverPrimaryAction;
  renderHighlightedText: (
    text: string,
    onOpenShellPath?: (path: string) => void,
    highlightHitRanges?: readonly ClipHighlightHitRange[]
  ) => JSX.Element[];
  openShellPathFromInline: (path: string) => void;
  onDragStart: (item: ClipItemDto, event: DragEvent<HTMLLIElement>) => void;
  onClick: (index: number, event: MouseEvent<HTMLLIElement>) => void;
  onDoubleClick: (index: number, event: MouseEvent<HTMLLIElement>) => void;
  onContextMenu: (index: number, event: MouseEvent<HTMLLIElement>) => void;
  onMouseEnterFile: (id: string) => void;
  onPrimaryAction: (id: string) => void;
  onEdit: (id: string) => void;
  onTogglePin: (id: string) => void;
  onFavorite?: (id: string) => void;
  onDelete: (id: string) => void;
  onOpenFilePath: (path: string) => void;
  onFileChipThumbLoaded: (path: string, width: number, height: number) => void;
  onImageLoaded: (
    id: string,
    event: SyntheticEvent<HTMLImageElement>,
    options?: { listMaxHeightPx?: number; headProbeUrl?: string }
  ) => void;
  onListImageHoverEnter: (thumb: HTMLImageElement, srcOverride?: string) => void;
  onListImageHoverLeave: () => void;
};

export function ClipListItemMinimalRow(props: ClipListItemMinimalRowProps): JSX.Element {
  const {
    item,
    index,
    selected,
    active,
    tooltipFullText,
    highlightedText,
    highlightHitRanges,
    filePrimary,
    fileDisplayEntries,
    isFileItem,
    isImageItem,
    singleImageFileEntry,
    textLineImagePath,
    textLinePathMissing,
    listImagePreviewKey,
    clipListImagePreviewMaxHeightPx,
    imageDisplaySizes,
    imageNaturalByPath,
    showProcess = false,
    showTime = false,
    hoverActions,
    primaryAction,
    renderHighlightedText,
    openShellPathFromInline,
    onDragStart,
    onClick,
    onDoubleClick,
    onContextMenu,
    onMouseEnterFile,
    onPrimaryAction,
    onEdit,
    onTogglePin,
    onFavorite,
    onDelete,
    onOpenFilePath,
    onFileChipThumbLoaded,
    onImageLoaded,
    onListImageHoverEnter,
    onListImageHoverLeave
  } = props;

  const showListImagePreview =
    isImageItem || singleImageFileEntry != null || textLineImagePath !== "";

  const isStepItem =
    isStepClipKind(item.kind) && hasStepPresentationContent(item.stepPresentation);

  const filePreviewEntries = fileDisplayEntries.slice(0, fileChipPreviewLimit);
  const hasFileOverflow = fileDisplayEntries.length > filePreviewEntries.length;

  const fileSummaryText =
    fileDisplayEntries.length > 1
      ? `${filePrimary} (+${fileDisplayEntries.length - 1})`
      : filePrimary;

  const sourceProcessName = (item.sourceProcessName || "").trim();
  const naturalCreateTime = formatNaturalTime(item.createTime);
  const showProcessMeta = showProcess && !!sourceProcessName;
  const showTimeMeta = showTime && !!naturalCreateTime;

  return (
    <li
      role="option"
      aria-selected={selected}
      className={`item item--minimal ${item.isTop ? "item-top" : ""} ${selected ? "item-selected" : ""} ${active ? "item-active" : ""}`}
      draggable
      onDragStart={(event) => onDragStart(item, event)}
      onClick={(event) => onClick(index, event)}
      onDoubleClick={(event) => onDoubleClick(index, event)}
      onContextMenu={(event) => onContextMenu(index, event)}
      onMouseEnter={() => {
        if (isFileItem) {
          onMouseEnterFile(item.id);
        }
      }}
      title={tooltipFullText}
    >
      <ClipHistoryMarker item={item} />
      <div className="item-minimal-row">
        <div
          className={`item-minimal-body${showListImagePreview ? " item-minimal-body--image" : ""}${
            singleImageFileEntry ? " item-minimal-body--image-file" : ""
          }${isFileItem && fileDisplayEntries.length > 0 && !singleImageFileEntry ? " item-minimal-body--files" : ""}${
            showProcessMeta || showTimeMeta ? " item-minimal-body--meta" : ""
          }`}
        >
          {isFileItem ? (
            singleImageFileEntry ? (
              <div className="item-minimal-image-file">
                <ClipListLocalImagePreview
                  previewKey={listImagePreviewKey}
                  imageSrc={clipApi.localImageUrl(singleImageFileEntry.path)}
                  alt={singleImageFileEntry.name || filePrimary || "image preview"}
                  maxHeightPx={clipListImagePreviewMaxHeightPx}
                  displaySize={imageDisplaySizes[listImagePreviewKey]}
                  zoomStyle={getClipImageDpiCompensationZoomStyle() ?? undefined}
                  onImageLoaded={(key, event) =>
                    onImageLoaded(key, event, {
                      headProbeUrl: clipApi.localImageUrl(singleImageFileEntry.path)
                    })
                  }
                  onMouseEnterPreview={(thumb) =>
                    onListImageHoverEnter(thumb, clipApi.localImageUrl(singleImageFileEntry.path))
                  }
                  onMouseLeavePreview={onListImageHoverLeave}
                />
                <div
                  className={`item-minimal-file-caption${
                    singleImageFileEntry.exists === false ? " item-minimal-file-caption-missing" : ""
                  }`}
                  title={singleImageFileEntry.path}
                >
                  {singleImageFileEntry.name}
                </div>
              </div>
            ) : fileDisplayEntries.length > 0 ? (
              <div
                className="item-title primary-text item-file-primary item-file-primary-wrap item-minimal-file-wrap"
                title={tooltipFullText}
              >
                <div className="item-file-wrap">
                  {filePreviewEntries.map((entry, fileIndex) => {
                    const entryIsImage = entry.exists !== false && isLocalImageFilePath(entry.path);
                    const entryImageMetaLine = entryIsImage
                      ? formatListImageMetaLine(imageNaturalByPath[entry.path], entry.sizeBytes)
                      : undefined;
                    const showEntrySizeLabel =
                      !!entry.sizeLabel &&
                      !entryIsImage &&
                      fileIndex === filePreviewEntries.length - 1 &&
                      !hasFileOverflow;
                    return (
                      <div
                        key={entry.path}
                        className={`item-file-chip ${entry.exists === false ? "item-file-chip-missing" : ""}`}
                        title={entry.path}
                      >
                        <ClipListFileChipIcon
                          path={entry.path}
                          exists={entry.exists !== false}
                          onThumbLoaded={onFileChipThumbLoaded}
                        />
                        <span className="item-file-chip-name">{entry.name}</span>
                        {entryImageMetaLine ? (
                          <span className="item-file-chip-image-meta" title={entryImageMetaLine}>
                            {entryImageMetaLine}
                          </span>
                        ) : null}
                        {showEntrySizeLabel ? (
                          <span className="item-file-chip-size">{entry.sizeLabel}</span>
                        ) : null}
                        <button
                          type="button"
                          className="item-file-open-link"
                          aria-label={`打开 ${entry.name}`}
                          title={entry.exists === false ? "路径不存在" : "在资源管理器或默认应用中打开"}
                          disabled={entry.exists === false}
                          onClick={(event) => {
                            event.stopPropagation();
                            onOpenFilePath(entry.path);
                          }}
                        >
                          打开
                        </button>
                      </div>
                    );
                  })}
                  {hasFileOverflow ? (
                    <span
                      className="item-file-chip item-file-chip-ellipsis"
                      title={`还有 ${fileDisplayEntries.length - filePreviewEntries.length} 个文件`}
                    >
                      ...
                    </span>
                  ) : null}
                </div>
              </div>
            ) : (
              <div className="item-title primary-text item-minimal-text item-minimal-file-line" title={tooltipFullText}>
                {renderHighlightedText(
                  highlightedText || fileSummaryText,
                  openShellPathFromInline,
                  highlightHitRanges
                )}
              </div>
            )
          ) : isImageItem ? (
            <ClipListLocalImagePreview
              previewKey={listImagePreviewKey}
              imageSrc={clipApi.imageUrl(item.id)}
              alt={filePrimary || "image preview"}
              maxHeightPx={clipListImagePreviewMaxHeightPx}
              displaySize={imageDisplaySizes[listImagePreviewKey]}
              zoomStyle={getClipImageDpiCompensationZoomStyle() ?? undefined}
              onImageLoaded={onImageLoaded}
              onMouseEnterPreview={(thumb) => onListImageHoverEnter(thumb)}
              onMouseLeavePreview={onListImageHoverLeave}
            />
          ) : isStepItem && item.stepPresentation ? (
            <ClipStepListPreview presentation={item.stepPresentation} compact />
          ) : (
            <>
              {textLineImagePath ? (
                <ClipListLocalImagePreview
                  previewKey={listImagePreviewKey}
                  imageSrc={clipApi.localImageUrl(textLineImagePath)}
                  alt={filePrimary || "image preview"}
                  maxHeightPx={clipListImagePreviewMaxHeightPx}
                  displaySize={imageDisplaySizes[listImagePreviewKey]}
                  zoomStyle={getClipImageDpiCompensationZoomStyle() ?? undefined}
                  onImageLoaded={onImageLoaded}
                  onMouseEnterPreview={(thumb) =>
                    onListImageHoverEnter(thumb, clipApi.localImageUrl(textLineImagePath))
                  }
                  onMouseLeavePreview={onListImageHoverLeave}
                />
              ) : null}
              <div
                className={`item-title primary-text item-minimal-text${
                  textLinePathMissing ? " item-title--path-row" : ""
                }`}
                title={tooltipFullText}
              >
                {renderHighlightedText(highlightedText, openShellPathFromInline, highlightHitRanges)}
                {textLinePathMissing ? (
                  <span
                    className="item-path-missing-badge"
                    title="路径在磁盘上不存在或不可访问"
                    aria-label="路径不存在"
                  >
                    缺失
                  </span>
                ) : null}
              </div>
            </>
          )}
        </div>
        <div className="item-minimal-trail">
          <ClipListItemHoverActions
            variant="minimal"
            itemId={item.id}
            isTop={!!item.isTop}
            primaryAction={primaryAction}
            visibleActions={hoverActions}
            onPrimaryAction={onPrimaryAction}
            onEdit={onEdit}
            onTogglePin={onTogglePin}
            onFavorite={onFavorite}
            onDelete={onDelete}
          />
          {showProcessMeta ? (
            <span
              className="kind kind-process-icon"
              title={sourceProcessName}
              aria-label={`来源进程 ${sourceProcessName}`}
            >
              <IconControl proc={sourceProcessName} size={16} />
            </span>
          ) : null}
          {showTimeMeta ? (
            <span className="item-time" title={item.createTime}>
              {naturalCreateTime}
            </span>
          ) : null}
          <span className="item-index">{index + 1}</span>
        </div>
      </div>
    </li>
  );
}
