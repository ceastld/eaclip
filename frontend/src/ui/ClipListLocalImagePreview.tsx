import { type CSSProperties, type SyntheticEvent } from "react";
import { useRetryableImageSrc } from "../core/useRetryableImageSrc";

type ClipListLocalImagePreviewProps = {
  previewKey: string;
  imageSrc: string;
  alt: string;
  maxHeightPx: number;
  displaySize?: { dispW: number; dispH: number };
  zoomStyle?: CSSProperties;
  wrapClassName?: string;
  imgClassName?: string;
  onImageLoaded: (key: string, event: SyntheticEvent<HTMLImageElement>) => void;
  onMouseEnterPreview: (thumb: HTMLImageElement) => void;
  onMouseLeavePreview: () => void;
};

/** List-row raster preview (clip image or local file path). */
export function ClipListLocalImagePreview({
  previewKey,
  imageSrc,
  alt,
  maxHeightPx,
  displaySize,
  zoomStyle,
  wrapClassName = "item-image-wrap",
  imgClassName = "item-image-preview",
  onImageLoaded,
  onMouseEnterPreview,
  onMouseLeavePreview
}: ClipListLocalImagePreviewProps): JSX.Element | null {
  const { resolvedSrc, loadFailed, onImageError } = useRetryableImageSrc(imageSrc);

  if (loadFailed) {
    return null;
  }

  return (
    <>
      <div
        className={wrapClassName}
        onMouseEnter={(e) => {
          const thumb = e.currentTarget.querySelector<HTMLImageElement>("img");
          if (thumb) {
            onMouseEnterPreview(thumb);
          }
        }}
        onMouseLeave={onMouseLeavePreview}
      >
        <img
          key={resolvedSrc}
          className={imgClassName}
          src={resolvedSrc}
          alt={alt}
          draggable={false}
          loading="lazy"
          onLoad={(event) => onImageLoaded(previewKey, event)}
          onError={onImageError}
          style={{
            ...(zoomStyle ?? {}),
            ...(displaySize
              ? {
                  aspectRatio: `${displaySize.dispW} / ${displaySize.dispH}`,
                  maxWidth: "100%",
                  maxHeight: `${maxHeightPx}px`,
                  width: "auto",
                  height: "auto"
                }
              : { maxHeight: `${maxHeightPx}px` })
          }}
        />
      </div>
    </>
  );
}
