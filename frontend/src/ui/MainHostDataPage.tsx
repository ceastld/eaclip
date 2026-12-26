import { useCallback, useEffect, useRef, useState } from "react";

import { clipApi, type ClipDataPathsDto } from "../core/apiClient";
import { copyLatestClipHostLog } from "../core/copyLatestClipHostLog";
import { postMainHostCommand } from "../core/mainHostChrome";
import { useClipDeferredClear } from "../core/useClipDeferredClear";
import { ClipClearConfirmDialog, type ClipClearScope } from "./ClipClearConfirmDialog";
import { ClipDeferredClearBanner } from "./ClipDeferredClearBanner";

const DATA_LOCATION_CONFIG_ID = "dataLocation";

function resolveLocationMode(paths: ClipDataPathsDto): string {
  if (paths.envOverrideActive) {
    return "环境变量覆盖";
  }
  if (paths.fallbackFrom) {
    return "临时使用默认目录";
  }
  if (paths.sidecarOverridePath.trim()) {
    return "自定义";
  }
  return "内置默认";
}

export function MainHostDataPage(): JSX.Element {
  const [paths, setPaths] = useState<ClipDataPathsDto | null>(null);
  const [folderDraft, setFolderDraft] = useState("");
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [pickingFolder, setPickingFolder] = useState(false);
  const pickingFolderRef = useRef(false);
  const [switchingLegacy, setSwitchingLegacy] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [clearConfirmOpen, setClearConfirmOpen] = useState(false);
  const [clearConfirmScope, setClearConfirmScope] = useState<ClipClearScope>("nonTop");
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const { pending, secondsLeft, scheduleFromResult, cancelPending } = useClipDeferredClear();

  const onCopyLatestLog = useCallback(async (): Promise<void> => {
    const result = await copyLatestClipHostLog();
    if (result.ok) {
      setNotice("已复制最新日志到剪贴板");
      return;
    }

    setError(result.error);
  }, []);

  const refresh = useCallback(async (): Promise<void> => {
    setLoading(true);
    setError("");
    try {
      const next = await clipApi.getDataPaths();
      setPaths(next);
      setFolderDraft(next.sidecarOverridePath.trim());
    } catch (err) {
      setError((err as Error).message || "无法加载数据路径");
      setPaths(null);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const openPath = useCallback(async (path: string): Promise<void> => {
    setError("");
    try {
      await clipApi.openShellPath(path);
    } catch (err) {
      setError((err as Error).message || "无法打开文件夹");
    }
  }, []);

  const onPickFolder = useCallback(async (): Promise<void> => {
    if (pickingFolderRef.current) return;
    pickingFolderRef.current = true;
    setPickingFolder(true);
    setError("");
    try {
      const initial = folderDraft.trim() || paths?.dataRoot.trim() || undefined;
      const res = await clipApi.pickFolder(initial ? { initialPath: initial } : {});
      if (!res.cancelled && res.path) {
        setFolderDraft(res.path);
      }
    } catch (err) {
      setError((err as Error).message || "选择文件夹失败");
    } finally {
      pickingFolderRef.current = false;
      setPickingFolder(false);
    }
  }, [folderDraft, paths?.dataRoot]);

  const onSaveDataFolder = useCallback(async (): Promise<void> => {
    setSaving(true);
    setError("");
    setNotice("");
    try {
      const result = await clipApi.updateConfigForm(DATA_LOCATION_CONFIG_ID, {
        values: { dataFolder: folderDraft.trim() }
      });
      setNotice(result.messages?.map((message) => message.text).filter(Boolean).join("\n")
        || "已保存。若提示重启，请确认以使新位置生效。");
      await refresh();
    } catch (err) {
      setError((err as Error).message || "保存失败");
    } finally {
      setSaving(false);
    }
  }, [folderDraft, refresh]);

  const onResetDataFolder = useCallback(async (): Promise<void> => {
    if (!window.confirm("恢复内置默认数据位置？保存后需重启，不会自动迁移已有数据。")) {
      return;
    }

    setSaving(true);
    setError("");
    setNotice("");
    try {
      const result = await clipApi.updateConfigForm(DATA_LOCATION_CONFIG_ID, {
        values: { dataFolder: "" }
      });
      setFolderDraft("");
      setNotice(result.messages?.map((message) => message.text).filter(Boolean).join("\n")
        || "已恢复内置默认。若提示重启，请确认以使更改生效。");
      await refresh();
    } catch (err) {
      setError((err as Error).message || "恢复默认失败");
    } finally {
      setSaving(false);
    }
  }, [refresh]);

  const onUseLegacyDataFolder = useCallback(async (): Promise<void> => {
    setSaving(true);
    setSwitchingLegacy(true);
    setError("");
    setNotice("");
    try {
      const result = await clipApi.updateConfigForm(DATA_LOCATION_CONFIG_ID, {
        values: { useLegacyDataRoot: true }
      });
      setNotice(result.messages?.map((message) => message.text).filter(Boolean).join("\n")
        || "已保存旧数据位置，重启后生效。");
      await refresh();
    } catch (err) {
      setError((err as Error).message || "切换旧数据目录失败");
    } finally {
      setSwitchingLegacy(false);
      setSaving(false);
    }
  }, [refresh]);

  const openClearConfirm = useCallback((scope: ClipClearScope): void => {
    setClearConfirmScope(scope);
    setClearConfirmOpen(true);
  }, []);

  const onConfirmClear = useCallback(
    async (scope: ClipClearScope): Promise<void> => {
      setClearing(true);
      setError("");
      setNotice("");
      try {
        const result = scope === "all" ? await clipApi.clearAll() : await clipApi.clearNonTop();
        setClearConfirmOpen(false);
        if (result.itemCount <= 0) {
          setNotice(scope === "all" ? "没有可清空的记录。" : "没有可清空的非置顶记录。");
          return;
        }

        scheduleFromResult(result);
      } catch (err) {
        setError((err as Error).message || "清空失败");
      } finally {
        setClearing(false);
      }
    },
    [scheduleFromResult]
  );

  const onUndoClear = useCallback(async (): Promise<void> => {
    setClearing(true);
    setError("");
    setNotice("");
    try {
      await cancelPending();
      setNotice("已撤销清空。");
    } catch (err) {
      setError((err as Error).message || "撤销失败");
    } finally {
      setClearing(false);
    }
  }, [cancelPending]);

  const envLocked = paths?.envOverrideActive === true;
  const effectiveRoot = paths?.dataRoot ?? "";
  const locationMode = paths ? resolveLocationMode(paths) : "—";
  const pathPlaceholder = paths?.builtInDefaultDataRoot?.trim() || "留空使用内置默认";

  return (
    <div className="main-home-page main-host-data-page">
      {error ? <p className="main-host-data-alert is-error">{error}</p> : null}
      {notice ? <p className="main-host-data-alert is-notice">{notice}</p> : null}
      {pending ? (
        <ClipDeferredClearBanner
          pending={pending}
          secondsLeft={secondsLeft}
          busy={clearing}
          onUndo={() => void onUndoClear()}
        />
      ) : null}

      <section className="main-home-section" aria-label="数据位置">
        <div className="main-host-data-row-head">
          <span className="main-host-data-label">数据位置</span>
          <span className="main-host-data-meta">{loading ? "…" : locationMode}</span>
        </div>

        {paths?.fallbackFrom ? (
          <p className="main-host-data-alert is-notice">
            未在 {paths.fallbackFrom} 找到原数据库。重启时会重试，新记录仍保存在 {effectiveRoot}。
          </p>
        ) : null}

        {envLocked ? (
          <input
            type="text"
            className="main-host-data-path-input main-host-data-path-input--readonly"
            readOnly
            value={loading ? "" : effectiveRoot}
            placeholder={loading ? "正在加载…" : undefined}
            title={effectiveRoot || undefined}
            aria-label="当前数据路径"
          />
        ) : (
          <div className="main-host-data-path-row">
            <input
              id="main-host-data-folder-input"
              type="text"
              className="main-host-data-path-input"
              value={folderDraft}
              placeholder={pathPlaceholder}
              disabled={saving || loading || pickingFolder}
              title={`当前生效：${effectiveRoot || "—"}。保存后可能需重启，不会自动迁移数据。`}
              onChange={(event) => setFolderDraft(event.target.value)}
              aria-label="数据路径"
            />
            <button
              type="button"
              className="main-home-open-btn main-home-open-btn--ghost"
              disabled={saving || loading || pickingFolder}
              aria-busy={pickingFolder}
              onClick={() => void onPickFolder()}
            >
              {pickingFolder ? "选择中…" : "浏览"}
            </button>
            <button
              type="button"
              className="main-home-open-btn main-home-open-btn--accent"
              disabled={saving || loading || pickingFolder}
              onClick={() => void onSaveDataFolder()}
            >
              {saving ? "保存中" : "保存"}
            </button>
          </div>
        )}

        {envLocked ? (
          <p className="main-host-data-meta-line">环境变量已覆盖路径，无法在界面修改。</p>
        ) : null}

        <div className="main-host-data-links" role="group" aria-label="打开文件夹">
          <button
            type="button"
            className="main-host-data-link"
            disabled={!paths?.dataRoot}
            onClick={() => void openPath(paths!.dataRoot)}
          >
            打开数据
          </button>
          <button
            type="button"
            className="main-host-data-link"
            disabled={!paths?.logFolder}
            onClick={() => void openPath(paths!.logFolder)}
          >
            日志
          </button>
          <button
            type="button"
            className="main-host-data-link"
            disabled={!paths?.sidecarDirectory}
            onClick={() => void openPath(paths!.sidecarDirectory)}
          >
            配置
          </button>
          <button type="button" className="main-host-data-link" onClick={() => postMainHostCommand("openLog")}>
            最新日志
          </button>
          <button
            type="button"
            className="main-host-data-link"
            onClick={() => void onCopyLatestLog()}
          >
            复制日志
          </button>
          {!envLocked ? (
            <button
              type="button"
              className="main-host-data-link"
              disabled={saving || loading || pickingFolder || (locationMode === "内置默认" && !folderDraft.trim())}
              onClick={() => void onResetDataFolder()}
            >
              恢复默认
            </button>
          ) : null}
        </div>

        {paths && "legacyDataRoot" in paths && (!paths.fallbackFrom || paths.legacyDataRoot || paths.legacyDataError) ? (
          <div className="main-host-data-legacy">
            <div className="main-host-data-legacy-heading">
              <span className="main-host-data-label">旧版数据</span>
              <button
                type="button"
                className="main-home-open-btn main-home-open-btn--ghost"
                disabled={saving || loading || pickingFolder || envLocked || !paths.legacyDataRoot || paths.legacyDataRootActive}
                onClick={() => void onUseLegacyDataFolder()}
              >
                {switchingLegacy ? "切换中…" : paths.legacyDataRootActive ? "正在使用" : "使用旧数据目录"}
              </button>
            </div>
            {paths.legacyDataError ? (
              <p className="main-host-data-alert is-error">{paths.legacyDataError}</p>
            ) : paths.legacyDataRoot ? (
              <>
                <p className="main-host-data-legacy-path" title={paths.legacyDataRoot}>{paths.legacyDataRoot}</p>
                <p className="main-host-data-meta-line">
                  {paths.legacyDataRootActive
                    ? "历史、收藏和图片直接使用此目录。"
                    : "切换后重启，直接使用原有历史、收藏和图片。当前目录的数据会保留。"}
                </p>
              </>
            ) : (
              <p className="main-host-data-meta-line">未检测到旧版数据库。</p>
            )}
          </div>
        ) : null}
      </section>

      <section className="main-home-section main-host-data-maint" aria-label="维护">
        <span className="main-host-data-label">剪贴板</span>
        <div className="main-host-data-maint-actions">
          <button
            type="button"
            className="main-home-open-btn main-home-open-btn--ghost"
            disabled={clearing || pending != null}
            onClick={() => openClearConfirm("nonTop")}
          >
            清空非置顶
          </button>
          <button
            type="button"
            className="main-home-open-btn main-home-open-btn--ghost main-home-open-btn--danger"
            disabled={clearing || pending != null}
            onClick={() => openClearConfirm("all")}
          >
            清空全部
          </button>
          <button
            type="button"
            className="main-host-data-link"
            onClick={() => postMainHostCommand("restart")}
          >
            重启程序
          </button>
        </div>
      </section>

      <ClipClearConfirmDialog
        open={clearConfirmOpen}
        scope={clearConfirmScope}
        busy={clearing}
        onClose={() => setClearConfirmOpen(false)}
        onConfirm={(scope) => void onConfirmClear(scope)}
      />
    </div>
  );
}
