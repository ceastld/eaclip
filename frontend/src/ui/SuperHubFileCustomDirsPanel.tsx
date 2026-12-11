import { useCallback, useEffect, useState } from "react";
import { joinFileMenuPathLines, parseFileMenuPathLines } from "../core/fileMenuPaths";
import { getApiBase } from "../core/localBackendEndpoint";
import { FileMenuPathsEditor } from "./FileMenuPathsEditor";

type CustomPathsPayload = {
  lines?: string[];
  paths?: string[];
  openedFolders?: string[];
};

async function fileMenuRequest<T>(path: string, init?: RequestInit): Promise<T> {
  const response = await fetch(`${getApiBase()}${path}`, {
    ...init,
    headers: {
      Accept: "application/json",
      "Content-Type": "application/json; charset=utf-8",
      ...(init?.headers as Record<string, string> | undefined)
    }
  });
  if (!response.ok) {
    const text = await response.text();
    throw new Error(text || `HTTP ${response.status}`);
  }
  return (await response.json()) as T;
}

function linesFromPayload(data: CustomPathsPayload): string[] {
  if (data.lines && data.lines.length > 0) {
    return data.lines;
  }
  return data.paths ?? [];
}

export type SuperHubFileCustomDirsPanelProps = {
  open: boolean;
  onClose: () => void;
  onChanged?: () => void | Promise<void>;
  onStatus?: (message: string) => void;
};

/** Floating quick manager for FileMenuConfig.Files (independent of Favorites). */
export function SuperHubFileCustomDirsPanel({
  open,
  onClose,
  onChanged,
  onStatus
}: SuperHubFileCustomDirsPanelProps): JSX.Element | null {
  const [value, setValue] = useState("");
  const [busy, setBusy] = useState(false);

  const reload = useCallback(async () => {
    const data = await fileMenuRequest<CustomPathsPayload>("/file-menu/custom-paths");
    setValue(joinFileMenuPathLines(linesFromPayload(data)));
  }, []);

  useEffect(() => {
    if (!open) {
      return;
    }
    setBusy(true);
    void reload()
      .catch((err) => onStatus?.((err as Error).message || "加载失败"))
      .finally(() => setBusy(false));
  }, [open, onStatus, reload]);

  const persist = useCallback(
    async (nextValue: string) => {
      setValue(nextValue);
      setBusy(true);
      try {
        const data = await fileMenuRequest<CustomPathsPayload>("/file-menu/custom-paths", {
          method: "PUT",
          body: JSON.stringify({ lines: parseFileMenuPathLines(nextValue) })
        });
        setValue(joinFileMenuPathLines(linesFromPayload(data)));
        await onChanged?.();
      } catch (err) {
        onStatus?.((err as Error).message || "保存失败");
        await reload().catch(() => undefined);
      } finally {
        setBusy(false);
      }
    },
    [onChanged, onStatus, reload]
  );

  if (!open) {
    return null;
  }

  return (
    <div
      className="super-hub-file-dirs-panel"
      role="dialog"
      aria-label="管理自定义目录"
      onClick={(e) => e.stopPropagation()}
      onMouseDown={(e) => e.stopPropagation()}
    >
      <div className="super-hub-file-dirs-panel__head">
        <span className="super-hub-file-dirs-panel__title">自定义目录</span>
        <button type="button" className="super-hub-file-dirs-panel__close" onClick={onClose} title="关闭">
          ×
        </button>
      </div>
      <p className="super-hub-file-dirs-panel__hint">与收藏无关 · 出现在文件菜单根部</p>

      <FileMenuPathsEditor
        value={value}
        onChange={(v) => {
          void persist(v);
        }}
        ariaLabel="管理自定义目录"
        density="compact"
        disabled={busy}
        onStatus={onStatus}
      />
    </div>
  );
}
