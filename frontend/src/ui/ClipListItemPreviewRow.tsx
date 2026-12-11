import type { ClipItemDto } from "../core/apiClient";
import { getClipImageDpiCompensationZoomStyle } from "../core/clipRasterDisplayScale";
import { getClipKindDisplayLabel, isStepClipKind, isTextLikeClipKind } from "../core/clipKindUi";
import { cssBackgroundForInlineSwatch, renderTextWithInlineColorSwatches } from "../core/colorInlineTokens";
import { isImRichClipKind } from "../core/imRichTypes";
import { ClipListFileChipIcon } from "./ClipListFileChipIcon";
import { ClipStepListPreview, hasStepPresentationContent } from "./ClipStepListPreview";
import { ImRichMixedPreview } from "./ImRichMixedPreview";
import { IconControl } from "./IconControl";
import { quickPasteRowText, resolveQuickPasteDisplayImageSrc } from "./QuickPasteItemRow";

function fileNameFromPath(path: string): string {
  const slash = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return slash >= 0 ? path.slice(slash + 1) : path;
}

function resolvePureColorToken(text: string): string | null {
  const trimmed = text.trim();
  if (!trimmed || /\s/.test(trimmed)) {
    return null;
  }
  return cssBackgroundForInlineSwatch(trimmed);
}

export type ClipListItemPreviewRowProps = {
  item: ClipItemDto;
  /** Toast cards use a text-only type/source line instead of the process icon header. */
  hideTitle?: boolean;
  /** Short-lived visible toast cards should start their thumbnail without lazy-load delay. */
  eagerImage?: boolean;
};

/** Compact list-row preview for clipboard copy toast (matches ClipboardPage `.item` styling). */
export function ClipListItemPreviewRow(props: ClipListItemPreviewRowProps): JSX.Element {
  const { item, hideTitle = false, eagerImage = false } = props;
  const kindLabel = getClipKindDisplayLabel(item.kind);
  const sourceProcessName = item.sourceProcessName?.trim() ?? "";
  const displayText = quickPasteRowText(item);
  const isImageItem = item.kind === "ImageClipItem";
  const isFileItem = item.kind === "FileClipItem";
  const isStepItem = isStepClipKind(item.kind) && hasStepPresentationContent(item.stepPresentation);
  const imRichSegments = item.imRichSegments ?? [];
  const isImRichItem = isImRichClipKind(item.kind) && imRichSegments.length > 0;
  const imageSrc = resolveQuickPasteDisplayImageSrc(item);
  const pureColor =
    !imageSrc && !isFileItem && !isImRichItem && !isStepItem ? resolvePureColorToken(displayText) : null;
  const filePaths = (item.filePaths ?? []).map((path) => path.trim()).filter(Boolean);
  const fileCount = item.fileCount || filePaths.length || (isFileItem ? 1 : 0);
  const showFileList = isFileItem && !imageSrc;
  const dpiZoomStyle = getClipImageDpiCompensationZoomStyle();

  let body: JSX.Element;
  if (imageSrc) {
    body = (
      <>
        <div className="item-image-wrap">
          <img
            className="item-image-preview"
            src={imageSrc}
            alt={displayText || "image preview"}
            draggable={false}
            loading={eagerImage ? "eager" : "lazy"}
            decoding="async"
            style={dpiZoomStyle ?? undefined}
          />
        </div>
        {displayText && !isImageItem ? (
          <div className="clip-toast-item-preview__caption" title={displayText}>
            {displayText}
          </div>
        ) : null}
      </>
    );
  } else if (isImRichItem) {
    body = (
      <div className="clip-toast-item-preview__im-rich">
        <ImRichMixedPreview segments={imRichSegments} compact />
      </div>
    );
  } else if (isStepItem && item.stepPresentation) {
    body = <ClipStepListPreview presentation={item.stepPresentation} compact />;
  } else if (showFileList) {
    const previewPaths = filePaths.slice(0, 3);
    body = (
      <div className="clip-toast-item-preview__files">
        {previewPaths.length > 0 ? (
          previewPaths.map((path) => (
            <div key={path} className="item-file-chip" title={path}>
              <ClipListFileChipIcon path={path} exists size={14} />
              <span className="item-file-chip-name">{fileNameFromPath(path)}</span>
            </div>
          ))
        ) : (
          <div className="item-file-chip" title={displayText}>
            <ClipListFileChipIcon path={displayText} exists size={14} />
            <span className="item-file-chip-name">{displayText || "文件"}</span>
          </div>
        )}
        {fileCount > previewPaths.length ? (
          <div
            className="item-file-chip item-file-chip-ellipsis"
            title={`还有 ${fileCount - previewPaths.length} 个文件`}
          >
            +{fileCount - previewPaths.length}
          </div>
        ) : null}
      </div>
    );
  } else if (pureColor) {
    body = (
      <div className="clip-toast-item-preview__color">
        <span
          className="clip-toast-item-preview__color-swatch"
          style={{ backgroundColor: pureColor }}
          aria-hidden
        />
        <span className="clip-toast-item-preview__color-value">{pureColor}</span>
      </div>
    );
  } else {
    const textContent = displayText || (isTextLikeClipKind(item.kind) ? "空文本" : kindLabel);
    body = (
      <div className="item-title primary-text clip-toast-item-preview__text" title={displayText}>
        {renderTextWithInlineColorSwatches(textContent, `toast_${item.id}`)}
      </div>
    );
  }

  return (
    <div className="clip-toast-item-preview">
      {hideTitle ? (
        <div className="clip-toast-item-preview__meta">
          <span className="clip-toast-item-preview__kind">{kindLabel}</span>
          {sourceProcessName ? (
            <span className="clip-toast-item-preview__source" title={sourceProcessName}>
              {sourceProcessName}
            </span>
          ) : null}
        </div>
      ) : null}
      {!hideTitle && sourceProcessName ? (
        <div className="item-header">
          <div className="item-title-wrap">
            <span
              className="kind kind-process-icon"
              title={sourceProcessName}
              aria-label={`来源进程 ${sourceProcessName}`}
            >
              <IconControl proc={sourceProcessName} size={14} />
            </span>
          </div>
        </div>
      ) : null}
      <div
        className={[
          "item-main",
          imageSrc ? "item-main--image" : "",
          isFileItem ? "item-main--file" : "",
          isImRichItem ? "item-main--im-rich" : "",
          isStepItem ? "item-main--step" : ""
        ]
          .filter(Boolean)
          .join(" ")}
      >
        {body}
        {!imageSrc && !hideTitle ? <span className="kind kind--item-float">{kindLabel}</span> : null}
      </div>
    </div>
  );
}
