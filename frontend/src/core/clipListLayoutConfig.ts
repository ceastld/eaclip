export type ClipListLayoutDensity = "compact" | "relaxed";

export function normalizeClipListLayoutDensity(raw: string | undefined | null): ClipListLayoutDensity {
  const v = (raw ?? "").toLowerCase().trim();
  return v === "relaxed" ? "relaxed" : "compact";
}

export type ClipListDisplayMode = "standard" | "minimal";

export function normalizeClipListDisplayMode(raw: string | undefined | null): ClipListDisplayMode {
  const v = (raw ?? "").toLowerCase().trim();
  return v === "minimal" ? "minimal" : "standard";
}

export const DEFAULT_CLIP_LIST_IMAGE_PREVIEW_MAX_HEIGHT_PX = 160;
export const CLIP_LIST_IMAGE_PREVIEW_MAX_HEIGHT_MIN_PX = 40;
export const CLIP_LIST_IMAGE_PREVIEW_MAX_HEIGHT_MAX_PX = 640;

export function normalizeClipListImagePreviewMaxHeightPx(raw: number | undefined | null): number {
  const n = raw ?? DEFAULT_CLIP_LIST_IMAGE_PREVIEW_MAX_HEIGHT_PX;
  if (!Number.isFinite(n) || n <= 0) {
    return DEFAULT_CLIP_LIST_IMAGE_PREVIEW_MAX_HEIGHT_PX;
  }
  return Math.max(
    CLIP_LIST_IMAGE_PREVIEW_MAX_HEIGHT_MIN_PX,
    Math.min(CLIP_LIST_IMAGE_PREVIEW_MAX_HEIGHT_MAX_PX, Math.round(n))
  );
}
