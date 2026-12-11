import type { ClipItemDto, ClipPinOverlayProviderApi, ClipPinOverlayStatusDto } from "./apiClient";
import { clipApi } from "./apiClient";
import { isLocalImageFilePath, isTextLineLocalImagePath } from "./localImagePath";
import { getSingleLinePathCandidateForListItem } from "./localPathProbe";

/** Whether the quick-paste row represents a pin-able raster image. */
export function canQuickPastePinOverlay(item: ClipItemDto): boolean {
  if (item.kind === "ImageClipItem") {
    return true;
  }

  if (item.kind === "FileClipItem") {
    const path = item.filePaths?.[0]?.trim() ?? "";
    return item.fileCount === 1 && path !== "" && isLocalImageFilePath(path);
  }

  const candidate = getSingleLinePathCandidateForListItem(item);
  return !!(candidate && isTextLineLocalImagePath(candidate));
}

export function resolveDefaultPinOverlayProvider(
  status: ClipPinOverlayStatusDto
): ClipPinOverlayProviderApi | null {
  if (status.snipasteAvailable) {
    return "snipaste";
  }
  if (status.pixPinAvailable) {
    return "pixpin";
  }
  return null;
}

export function canQuickPastePinOverlayWithStatus(
  item: ClipItemDto,
  status: ClipPinOverlayStatusDto
): boolean {
  return canQuickPastePinOverlay(item) && resolveDefaultPinOverlayProvider(status) !== null;
}

export function pinOverlayProviderLabel(provider: ClipPinOverlayProviderApi): string {
  return provider === "snipaste" ? "Snipaste" : "PixPin";
}

function isDevPreviewWithoutWebView(): boolean {
  return import.meta.env.DEV && !window.chrome?.webview?.postMessage;
}

export async function runQuickPastePinOverlay(
  itemId: string,
  provider: ClipPinOverlayProviderApi
): Promise<void> {
  if (!itemId.trim()) {
    return;
  }
  if (isDevPreviewWithoutWebView()) {
    console.log("[quick-paste] pinOverlay", { itemId, provider });
    return;
  }
  try {
    await clipApi.pinOverlay({ ids: [itemId], provider });
  } catch (error) {
    console.warn("[quick-paste] pinOverlay failed", error);
  }
}
