type ClipOleDragHost = {
  BeginOleDrag: (idsJson: string) => void;
};

/**
 * Starts a native OLE drag on the ClipHost WebView2 shell with the same DataObject formats as in-app copy,
 * without writing the system clipboard. No-op when not inside WebView2 or when host bridge is unavailable.
 */
export function tryBeginOleDragFromClipHost(ids: string[], onError?: (error: Error) => void): boolean {
  if (ids.length === 0) {
    return false;
  }

  const native = (window as unknown as {
    __clipHostNative?: { beginOleDrag: (ids: string[]) => Promise<void> };
  }).__clipHostNative;
  if (native) {
    void native.beginOleDrag(ids).catch((error) => {
      const failure = error instanceof Error ? error : new Error(String(error));
      console.warn("[ClipHost] OLE drag failed", failure);
      onError?.(failure);
    });
    return true;
  }

  const bridge = (
    window as unknown as {
      chrome?: { webview?: { hostObjects?: { sync?: { clipOleDrag?: ClipOleDragHost } } } };
    }
  ).chrome?.webview?.hostObjects?.sync?.clipOleDrag;

  if (!bridge?.BeginOleDrag) {
    return false;
  }

  try {
    bridge.BeginOleDrag(JSON.stringify(ids));
    return true;
  } catch {
    return false;
  }
}
