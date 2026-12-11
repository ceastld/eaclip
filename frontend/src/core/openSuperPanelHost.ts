import { clipApi } from "./apiClient";
import { isClipHostWebView, isDevPreviewShellEnabled } from "./clipHostEnvironment";

export type OpenSuperPanelHostOptions = {
  favorId?: string;
  folderId?: string;
};

/** Opens the dedicated super-panel window (or dev preview route). */
export async function openSuperPanelHost(options?: OpenSuperPanelHostOptions): Promise<void> {
  if (isClipHostWebView()) {
    await clipApi.showPanelHost({
      favorId: options?.favorId,
      folderId: options?.folderId
    });
    return;
  }

  if (isDevPreviewShellEnabled()) {
    const params = new URLSearchParams();
    if (options?.favorId) {
      params.set("favorId", options.favorId);
    }
    if (options?.folderId) {
      params.set("folderId", options.folderId);
    }
    const qs = params.toString();
    window.location.assign(qs ? `/panel?${qs}` : "/panel");
    return;
  }

  await clipApi.showPanelHost({
    favorId: options?.favorId,
    folderId: options?.folderId
  });
}
