import type { ClipItemDto } from "../core/apiClient";
import {
  CeaClipHostToastEvent,
  type ClipHostToastDetail
} from "../core/clipHostToast";
import { quickPasteDevPreviewItems, resolveQuickPasteDevPreviewImageSrc } from "./quickPasteDevPreview";

const quickPasteDevPreviewById = Object.fromEntries(
  quickPasteDevPreviewItems.map((item) => [item.id, item])
) as Record<string, ClipItemDto>;

function requireDevPreviewItem(id: string): ClipItemDto {
  const item = quickPasteDevPreviewById[id];
  if (!item) {
    throw new Error(`Missing copy-toast DEV preview sample: ${id}`);
  }
  return item;
}

export type CopyToastDevPreviewButton = {
  id: string;
  label: string;
  item: ClipItemDto;
};

/** One representative sample per toast type for DEV /overlay/copy-toast toolbar buttons. */
export const copyToastDevPreviewButtons: readonly CopyToastDevPreviewButton[] = [
  { id: "text", label: "文本", item: requireDevPreviewItem("dev-qp-1") },
  { id: "image", label: "图片", item: requireDevPreviewItem("dev-qp-7") },
  { id: "file", label: "文件", item: requireDevPreviewItem("dev-qp-5") },
  { id: "im-rich", label: "IM图文", item: requireDevPreviewItem("dev-qp-9") },
  { id: "html", label: "HTML", item: requireDevPreviewItem("dev-qp-8") },
  { id: "color", label: "颜色", item: requireDevPreviewItem("dev-qp-4") }
];

/** Flat list of toolbar samples (matches host clip-preview-only toast). */
export const copyToastDevPreviewItems: readonly ClipItemDto[] = copyToastDevPreviewButtons.map(
  (button) => button.item
);

/**
 * DEV overlay preview duration. `0` = permanent (no auto-dismiss) for CSS tuning.
 * Host production toasts still use their own short durations via ClipHost events.
 */
export const COPY_TOAST_DEV_PREVIEW_DURATION_MS = 0;

/** Stagger interval when firing every toolbar sample via Show All. */
export const COPY_TOAST_DEV_PREVIEW_SHOW_ALL_STAGGER_MS = 120;

/** Sample types auto-mounted on `/overlay/copy-toast` for a stable visual tuning surface. */
export const COPY_TOAST_DEV_PREVIEW_AUTO_SHOW_IDS: readonly string[] = ["text", "image", "file"];

/** DEV-only fallback thumbnail when host image endpoints are not available. */
export function resolveCopyToastDevPreviewImageSrc(item: ClipItemDto): string | null {
  return resolveQuickPasteDevPreviewImageSrc(item);
}

export function buildCopyToastDevPreviewDetail(
  clipItem: ClipItemDto,
  durationMs = COPY_TOAST_DEV_PREVIEW_DURATION_MS
): ClipHostToastDetail {
  return {
    kind: "success",
    placement: "bottom-center",
    durationMs,
    clipItem
  };
}

export function dispatchCopyToastDevPreview(
  clipItem: ClipItemDto,
  durationMs?: number
): void {
  window.dispatchEvent(
    new CustomEvent(CeaClipHostToastEvent, {
      detail: buildCopyToastDevPreviewDetail(clipItem, durationMs)
    })
  );
}

export function dispatchAllCopyToastDevPreviewSamples(
  durationMs = COPY_TOAST_DEV_PREVIEW_DURATION_MS,
  staggerMs = COPY_TOAST_DEV_PREVIEW_SHOW_ALL_STAGGER_MS
): void {
  copyToastDevPreviewButtons.forEach((button, index) => {
    window.setTimeout(() => {
      dispatchCopyToastDevPreview(button.item, durationMs);
    }, index * staggerMs);
  });
}
