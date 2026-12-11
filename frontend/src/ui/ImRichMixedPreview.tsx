import { clipApi } from "../core/apiClient";
import type { ImRichSegmentDto } from "../core/imRichTypes";
import {
  IM_RICH_MIXED_PREVIEW_COMPACT_IMAGE_MAX_HEIGHT_PX,
  IM_RICH_MIXED_PREVIEW_IMAGE_MAX_HEIGHT_PX
} from "../core/imRichTypes";
import { isLocalImageFilePath } from "../core/localImagePath";

type ImRichMixedPreviewProps = {
  segments: readonly ImRichSegmentDto[];
  maxImageHeightPx?: number;
  compact?: boolean;
  onImageMouseEnter?: (thumb: HTMLImageElement, src: string) => void;
  onImageMouseLeave?: () => void;
};

function segmentImageSrc(segment: ImRichSegmentDto): string | null {
  const path = (segment.path ?? "").trim();
  if (!path || !isLocalImageFilePath(path)) {
    return null;
  }
  return clipApi.localImageUrl(path);
}

/** Inline mixed text + image preview for IM rich clipboard rows. */
export function ImRichMixedPreview({
  segments,
  maxImageHeightPx = IM_RICH_MIXED_PREVIEW_IMAGE_MAX_HEIGHT_PX,
  compact = false,
  onImageMouseEnter,
  onImageMouseLeave
}: ImRichMixedPreviewProps): JSX.Element | null {
  if (!segments.length) {
    return null;
  }

  const effectiveImageMaxHeightPx = compact
    ? IM_RICH_MIXED_PREVIEW_COMPACT_IMAGE_MAX_HEIGHT_PX
    : maxImageHeightPx;

  return (
    <div className={`im-rich-preview${compact ? " im-rich-preview--compact" : ""}`}>
      <div className="im-rich-preview-flow">
        {segments.map((segment, index) => {
          const key = `${segment.kind}-${index}`;
          if (segment.kind === "image") {
            const src = segmentImageSrc(segment);
            if (!src) {
              return (
                <span key={key} className="im-rich-preview-chip im-rich-preview-chip--missing">
                  [图片不可用]
                </span>
              );
            }
            return (
              <span key={key} className="im-rich-preview-image-wrap">
                <img
                  className="im-rich-preview-image"
                  src={src}
                  alt=""
                  draggable={false}
                  loading="lazy"
                  style={{ maxHeight: `${effectiveImageMaxHeightPx}px` }}
                  onMouseEnter={(e) => onImageMouseEnter?.(e.currentTarget, src)}
                  onMouseLeave={onImageMouseLeave}
                />
              </span>
            );
          }

          if (segment.kind === "file") {
            const path = (segment.path ?? "").trim();
            const name = path.split(/[/\\]/u).pop() || "[文件]";
            return (
              <span key={key} className="im-rich-preview-chip im-rich-preview-chip--file" title={path}>
                {name}
              </span>
            );
          }

          if (segment.kind === "placeholder") {
            return (
              <span key={key} className="im-rich-preview-chip im-rich-preview-chip--placeholder">
                {segment.text ?? "[表情]"}
              </span>
            );
          }

          const text = (segment.text ?? "").trim();
          if (!text) {
            return null;
          }
          return (
            <span key={key} className="im-rich-preview-text">
              {text}
            </span>
          );
        })}
      </div>
    </div>
  );
}
