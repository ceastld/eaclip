import {
  DEV_PREVIEW_CLIPBOARD_WINDOW_HEIGHT_PX,
  DEV_PREVIEW_CLIPBOARD_WINDOW_WIDTH_PX
} from "./devPreviewWindowSizes";

export const DEV_PREVIEW_WINDOW_MIN_WIDTH_PX = 320;
export const DEV_PREVIEW_WINDOW_MIN_HEIGHT_PX = 400;
export const DEV_PREVIEW_WINDOW_GEOMETRY_STORAGE_KEY = "intellitools.devPreview.clipboardWindowGeometry";

export type DevPreviewWindowGeometry = {
  x: number;
  y: number;
  width: number;
  height: number;
};

export type DevPreviewWindowResizeDirection =
  | "n"
  | "s"
  | "e"
  | "w"
  | "ne"
  | "nw"
  | "se"
  | "sw";

export const DEV_PREVIEW_WINDOW_RESIZE_DIRECTIONS: readonly DevPreviewWindowResizeDirection[] = [
  "n",
  "s",
  "e",
  "w",
  "ne",
  "nw",
  "se",
  "sw"
];

export const DEV_PREVIEW_WINDOW_DEFAULT_GEOMETRY: DevPreviewWindowGeometry = {
  x: 0,
  y: 0,
  width: DEV_PREVIEW_CLIPBOARD_WINDOW_WIDTH_PX,
  height: DEV_PREVIEW_CLIPBOARD_WINDOW_HEIGHT_PX
};

export function readDevPreviewWindowGeometryFromSession(): DevPreviewWindowGeometry | null {
  if (typeof window === "undefined") {
    return null;
  }

  try {
    const raw = window.sessionStorage.getItem(DEV_PREVIEW_WINDOW_GEOMETRY_STORAGE_KEY);
    if (!raw) {
      return null;
    }

    const parsed = JSON.parse(raw) as Partial<DevPreviewWindowGeometry>;
    if (
      typeof parsed.x !== "number" ||
      typeof parsed.y !== "number" ||
      typeof parsed.width !== "number" ||
      typeof parsed.height !== "number" ||
      !Number.isFinite(parsed.x) ||
      !Number.isFinite(parsed.y) ||
      !Number.isFinite(parsed.width) ||
      !Number.isFinite(parsed.height)
    ) {
      return null;
    }

    return {
      x: parsed.x,
      y: parsed.y,
      width: parsed.width,
      height: parsed.height
    };
  } catch {
    return null;
  }
}

export function writeDevPreviewWindowGeometryToSession(geometry: DevPreviewWindowGeometry): void {
  try {
    window.sessionStorage.setItem(DEV_PREVIEW_WINDOW_GEOMETRY_STORAGE_KEY, JSON.stringify(geometry));
  } catch {
    // Ignore quota / private mode failures.
  }
}

export function clampDevPreviewWindowGeometry(
  geometry: DevPreviewWindowGeometry,
  frameWidth: number,
  frameHeight: number
): DevPreviewWindowGeometry {
  const maxWidth = Math.max(DEV_PREVIEW_WINDOW_MIN_WIDTH_PX, frameWidth);
  const maxHeight = Math.max(DEV_PREVIEW_WINDOW_MIN_HEIGHT_PX, frameHeight);

  let width = Math.min(Math.max(geometry.width, DEV_PREVIEW_WINDOW_MIN_WIDTH_PX), maxWidth);
  let height = Math.min(Math.max(geometry.height, DEV_PREVIEW_WINDOW_MIN_HEIGHT_PX), maxHeight);
  let x = geometry.x;
  let y = geometry.y;

  if (x + width > frameWidth) {
    x = Math.max(0, frameWidth - width);
  }
  if (y + height > frameHeight) {
    y = Math.max(0, frameHeight - height);
  }

  x = Math.max(0, Math.min(x, Math.max(0, frameWidth - width)));
  y = Math.max(0, Math.min(y, Math.max(0, frameHeight - height)));

  return { x, y, width, height };
}

export function centerDevPreviewWindowGeometry(
  geometry: DevPreviewWindowGeometry,
  frameWidth: number,
  frameHeight: number
): DevPreviewWindowGeometry {
  const clamped = clampDevPreviewWindowGeometry(geometry, frameWidth, frameHeight);
  return {
    ...clamped,
    x: Math.max(0, (frameWidth - clamped.width) / 2),
    y: Math.max(0, (frameHeight - clamped.height) / 2)
  };
}

export function resizeDevPreviewWindowGeometry(
  geometry: DevPreviewWindowGeometry,
  direction: DevPreviewWindowResizeDirection,
  deltaX: number,
  deltaY: number,
  frameWidth: number,
  frameHeight: number
): DevPreviewWindowGeometry {
  let { x, y, width, height } = geometry;

  if (direction.includes("e")) {
    width += deltaX;
  }
  if (direction.includes("w")) {
    width -= deltaX;
    x += deltaX;
  }
  if (direction.includes("s")) {
    height += deltaY;
  }
  if (direction.includes("n")) {
    height -= deltaY;
    y += deltaY;
  }

  if (width < DEV_PREVIEW_WINDOW_MIN_WIDTH_PX) {
    if (direction.includes("w")) {
      x -= DEV_PREVIEW_WINDOW_MIN_WIDTH_PX - width;
    }
    width = DEV_PREVIEW_WINDOW_MIN_WIDTH_PX;
  }
  if (height < DEV_PREVIEW_WINDOW_MIN_HEIGHT_PX) {
    if (direction.includes("n")) {
      y -= DEV_PREVIEW_WINDOW_MIN_HEIGHT_PX - height;
    }
    height = DEV_PREVIEW_WINDOW_MIN_HEIGHT_PX;
  }

  return clampDevPreviewWindowGeometry({ x, y, width, height }, frameWidth, frameHeight);
}
