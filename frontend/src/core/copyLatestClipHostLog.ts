import { clipApi } from "./apiClient";
import { copyTextToClipboard } from "./copyTextToClipboard";

export type CopyLatestClipHostLogResult =
  | { ok: true }
  | { ok: false; error: string };

/** Fetches the latest log file from loopback API and copies it in the WebView. */
export async function copyLatestClipHostLog(): Promise<CopyLatestClipHostLogResult> {
  try {
    const { text } = await clipApi.getLatestLog();
    const copied = await copyTextToClipboard(text);
    if (!copied) {
      return { ok: false, error: "无法写入剪贴板" };
    }

    return { ok: true };
  } catch (err) {
    return {
      ok: false,
      error: (err as Error)?.message || "读取日志失败"
    };
  }
}
