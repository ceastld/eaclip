import { useMemo, type ReactNode } from "react";
import type { ClipItemDto } from "../core/apiClient";
import { clipApi } from "../core/apiClient";
import { getClipImageDpiCompensationZoomStyle } from "../core/clipRasterDisplayScale";
import { isDevPreviewShellEnabled } from "../core/clipHostEnvironment";
import { rewriteLoopbackApiUrl } from "../core/localBackendEndpoint";
import { useLocalApiPort } from "../core/useLocalApiPort";
import { cssBackgroundForInlineSwatch, renderTextWithInlineColorSwatches } from "../core/colorInlineTokens";
import { isLocalImageFilePath, isTextLineLocalImagePath } from "../core/localImagePath";
import { getSingleLinePathCandidateForListItem } from "../core/localPathProbe";
import { ClipListFileChipIcon } from "./ClipListFileChipIcon";
import { resolveQuickPasteDevPreviewImageSrc } from "./quickPasteDevPreview";

export function quickPasteRowText(item: ClipItemDto): string {
  return (item.displayText || item.summary || item.title || "").replace(/\s+/g, " ").trim();
}

export function resolveQuickPasteImageSrc(item: ClipItemDto): string | null {
  const isImageItem = item.kind === "ImageClipItem";
  const isFileItem = item.kind === "FileClipItem";

  if (isImageItem) {
    const path = item.filePaths?.[0]?.trim();
    if (path) {
      return clipApi.localImageUrl(path);
    }
    if (item.id) {
      return clipApi.imageUrl(item.id);
    }
    return null;
  }

  if (isFileItem) {
    const path = item.filePaths?.[0]?.trim() ?? "";
    if (item.fileCount === 1 && path && isLocalImageFilePath(path)) {
      return clipApi.localImageUrl(path);
    }
    return null;
  }

  const candidate = getSingleLinePathCandidateForListItem(item);
  if (candidate && isTextLineLocalImagePath(candidate)) {
    return clipApi.localImageUrl(candidate);
  }

  return null;
}

/** Host image URL with DEV browser preview fallback for bundled sample assets. */
export function resolveQuickPasteDisplayImageSrc(item: ClipItemDto): string | null {
  if (isDevPreviewShellEnabled()) {
    const devSrc = resolveQuickPasteDevPreviewImageSrc(item);
    if (devSrc) {
      return devSrc;
    }
  }
  return resolveQuickPasteImageSrc(item);
}

function resolvePureColorToken(text: string): string | null {
  const trimmed = text.trim();
  if (!trimmed || /\s/.test(trimmed)) {
    return null;
  }
  return cssBackgroundForInlineSwatch(trimmed);
}

type QuickPasteItemRowProps = {
  item: ClipItemDto;
  displayNumber: number;
  isPinnedIndex: boolean;
  active: boolean;
};

/** Single quick-paste list row with compact image / file / color previews. */
export function QuickPasteItemRow({
  item,
  displayNumber,
  isPinnedIndex,
  active
}: QuickPasteItemRowProps): JSX.Element {
  const text = quickPasteRowText(item);
  const imageSrc = resolveQuickPasteDisplayImageSrc(item);
  const loopbackPort = useLocalApiPort();
  const resolvedImageSrc = useMemo(
    () => (imageSrc ? rewriteLoopbackApiUrl(imageSrc, loopbackPort) : null),
    [imageSrc, loopbackPort]
  );
  const pureColor = !imageSrc ? resolvePureColorToken(text) : null;
  const isFileItem = item.kind === "FileClipItem";
  const filePath = item.filePaths?.[0]?.trim() ?? "";
  const showFileLead = isFileItem && !imageSrc && filePath !== "";
  const dpiZoomStyle = getClipImageDpiCompensationZoomStyle();

  let textNodes: ReactNode;
  if (pureColor) {
    textNodes = <span className="inline-color-value">{pureColor}</span>;
  } else if (text) {
    textNodes = renderTextWithInlineColorSwatches(text, `qp_${item.id || displayNumber}`);
  } else {
    textNodes = "…";
  }

  const rowClass = [
    "quick-paste-overlay-item",
    active ? "quick-paste-overlay-item--active" : "",
    imageSrc || pureColor || showFileLead ? "quick-paste-overlay-item--with-lead" : ""
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <li className={rowClass}>
      <span
        className={[
          "quick-paste-overlay-index",
          isPinnedIndex ? "quick-paste-overlay-index--pinned" : ""
        ]
          .filter(Boolean)
          .join(" ")}
      >
        {displayNumber}
      </span>
      {resolvedImageSrc ? (
        <img
          className="quick-paste-overlay-thumb"
          src={resolvedImageSrc}
          alt=""
          draggable={false}
          loading="lazy"
          style={dpiZoomStyle ?? undefined}
        />
      ) : pureColor ? (
        <span
          className="quick-paste-overlay-color-lead"
          style={{ backgroundColor: pureColor }}
          title={pureColor}
          aria-hidden
        />
      ) : showFileLead ? (
        <span className="quick-paste-overlay-file-lead" aria-hidden>
          <ClipListFileChipIcon path={filePath} exists size={36} />
        </span>
      ) : null}
      <span className="quick-paste-overlay-text" title={text}>
        {textNodes}
        {isFileItem && item.fileCount > 1 ? (
          <span className="quick-paste-overlay-file-count"> ({item.fileCount} 个文件)</span>
        ) : null}
      </span>
    </li>
  );
}
