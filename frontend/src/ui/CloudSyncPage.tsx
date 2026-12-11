import { useCallback, useEffect, useState, type ReactNode } from "react";
import {
  clipApi,
  type CloudSyncChangeEntryDto,
  type CloudSyncLogEntryDto,
  type CloudSyncSessionReportDto,
  type FavorCloudCleanupResultResponse,
  type FavorCloudPurgeResultResponse,
  type FavorCloudSyncProgressResponse,
  type FavorCloudSyncResultResponse,
  type FavorCloudSyncStatusResponse,
  type HealthCloudSyncProbeResponse
} from "../core/apiClient";
import {
  ClipListItemFaIcon,
  faLightBroom,
  faLightCloud,
  faLightCloudDownload,
  faLightCloudUpload,
  faLightRedo,
  faLightSync,
  faLightTrashAlt
} from "./clipListItemFaIcons";
import { useToast } from "./ToastHost";
import { onBridgeEvent } from "../bridge/hostClient";

type BusyAction = "" | "sync" | "cleanup" | "purge" | "refresh";

const OPERATION_TITLES: Record<Exclude<BusyAction, "">, string> = {
  sync: "同步收藏",
  cleanup: "整理删除记录",
  purge: "清空云端收藏",
  refresh: "刷新状态"
};

const FALLBACK_PROGRESS: Record<Exclude<BusyAction, "">, string> = {
  sync: "正在准备云同步…",
  cleanup: "正在准备清理…",
  purge: "正在删除云端收藏同步数据…",
  refresh: "正在读取同步状态…"
};

const BACKEND_OPERATION_TITLES: Record<string, string> = {
  sync: "同步收藏",
  cleanup: "整理删除记录",
  purge: "清空云端收藏"
};

function normalizeCloudSyncProgressPayload(data: unknown): FavorCloudSyncProgressResponse | null {
  if (!data || typeof data !== "object") {
    return null;
  }

  const raw = data as Record<string, unknown>;
  return {
    active: raw.active === true,
    operation: typeof raw.operation === "string" ? raw.operation : "",
    phase: typeof raw.phase === "string" ? raw.phase : "",
    message: typeof raw.message === "string" ? raw.message : "",
    current: typeof raw.current === "number" ? raw.current : 0,
    total: typeof raw.total === "number" ? raw.total : 0,
    elapsedMs: typeof raw.elapsedMs === "number" ? raw.elapsedMs : 0
  };
}

function resolveProgressTitle(
  busyAction: Exclude<BusyAction, "">,
  progress: FavorCloudSyncProgressResponse | null
): string {
  const operation = progress?.operation?.trim();
  if (operation && BACKEND_OPERATION_TITLES[operation]) {
    return BACKEND_OPERATION_TITLES[operation];
  }

  return OPERATION_TITLES[busyAction];
}

function resolveProgressMessage(
  busyAction: Exclude<BusyAction, "">,
  progress: FavorCloudSyncProgressResponse | null
): string {
  const message = progress?.message?.trim();
  if (message) {
    return message;
  }

  return FALLBACK_PROGRESS[busyAction];
}

function formatElapsed(ms: number): string {
  const sec = Math.max(0, Math.floor(ms / 1000));
  if (sec < 60) {
    return `${sec} 秒`;
  }
  return `${Math.floor(sec / 60)} 分 ${sec % 60} 秒`;
}

function CloudSyncProgressPanel(props: {
  busyAction: Exclude<BusyAction, "">;
  progress: FavorCloudSyncProgressResponse | null;
  elapsedMs: number;
}): JSX.Element {
  const title = resolveProgressTitle(props.busyAction, props.progress);
  const message = resolveProgressMessage(props.busyAction, props.progress);
  const total = props.progress?.total ?? 0;
  const current = props.progress?.current ?? 0;
  const elapsedMs = Math.max(props.elapsedMs, props.progress?.elapsedMs ?? 0);
  const percent = total > 0 ? Math.min(100, Math.round((current / total) * 100)) : null;

  return (
    <section className="cloud-sync-progress" role="status" aria-live="polite" aria-busy="true">
      <div className="cloud-sync-progress-header">
        <ClipListItemFaIcon
          glyph={faLightSync}
          size={16}
          className="cloud-sync-progress-icon cloud-sync-progress-icon--spin"
        />
        <div className="cloud-sync-progress-heading">
          <strong className="cloud-sync-progress-title">{title}进行中</strong>
          <span className="cloud-sync-progress-message">{message}</span>
        </div>
        <span className="cloud-sync-progress-elapsed">{formatElapsed(elapsedMs)}</span>
      </div>
      <div
        className={`cloud-sync-progress-bar${percent === null ? " cloud-sync-progress-bar--indeterminate" : ""}`}
        aria-hidden={percent === null && props.busyAction === "refresh"}
      >
        {percent !== null ? (
          <div
            className="cloud-sync-progress-bar-fill cloud-sync-progress-bar-fill--determinate"
            style={{ width: `${percent}%` }}
          />
        ) : (
          <div className="cloud-sync-progress-bar-fill cloud-sync-progress-bar-fill--indeterminate" />
        )}
      </div>
      {total > 0 ? <p className="cloud-sync-progress-meta">{current} / {total}</p> : null}
    </section>
  );
}

type CloudSyncStatusKind = 0 | 1 | 2 | 3 | 4;

const STATUS_LABELS: Record<CloudSyncStatusKind, string> = {
  0: "已同步",
  1: "云端较新",
  2: "本地较新",
  3: "冲突",
  4: "不可用"
};

const STATUS_NAME_LABELS: Record<string, string> = {
  UpToDate: "已同步",
  CloudAhead: "云端较新",
  LocalAhead: "本地较新",
  Conflict: "冲突",
  Unavailable: "不可用"
};

function formatStatusKind(kind: number | string | undefined): string {
  if (kind === undefined || kind === "") {
    return "未知";
  }
  if (typeof kind === "string") {
    return STATUS_NAME_LABELS[kind] ?? kind;
  }
  if (kind < 0 || kind > 4) {
    return "未知";
  }
  return STATUS_LABELS[kind as CloudSyncStatusKind];
}

function StatRow(props: { label: string; value: string | number; hint?: string }): JSX.Element {
  return (
    <div className="cloud-sync-stat-row">
      <span className="cloud-sync-stat-label">{props.label}</span>
      <span className="cloud-sync-stat-value" title={props.hint}>
        {props.value}
      </span>
    </div>
  );
}

function CloudSyncActionButton(props: {
  label: string;
  hint: string;
  glyph: Parameters<typeof ClipListItemFaIcon>[0]["glyph"];
  variant: "primary" | "danger" | "ghost";
  busy?: boolean;
  disabled?: boolean;
  onClick: () => void;
}): JSX.Element {
  return (
    <button
      type="button"
      className={`cloud-sync-btn cloud-sync-btn--${props.variant}${props.busy ? " is-busy" : ""}`}
      title={props.hint}
      disabled={props.disabled || props.busy}
      aria-busy={props.busy}
      onClick={props.onClick}
    >
      <ClipListItemFaIcon
        glyph={props.glyph}
        size={15}
        className={`cloud-sync-btn-icon${props.busy ? " cloud-sync-btn-icon--spin" : ""}`}
      />
      <span className="cloud-sync-btn-label">{props.busy ? `${props.label}…` : props.label}</span>
    </button>
  );
}

function SectionCard(props: { title: string; id: string; children: ReactNode }): JSX.Element {
  return (
    <section className="cloud-sync-card" aria-labelledby={props.id}>
      <h2 id={props.id} className="cloud-sync-card-title">
        {props.title}
      </h2>
      {props.children}
    </section>
  );
}

function formatLastSync(iso: string | null | undefined): string {
  if (!iso) {
    return "尚无记录";
  }

  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return "尚无记录";
  }

  return date.toLocaleString();
}

const LOG_LEVEL_LABELS: Record<string, string> = {
  info: "信息",
  warn: "警告",
  error: "错误"
};

function formatLogTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return iso;
  }

  return date.toLocaleString(undefined, {
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit"
  });
}

function CloudSyncChangeList(props: {
  title: string;
  entries: CloudSyncChangeEntryDto[];
  tone?: "delete" | "default";
}): JSX.Element | null {
  if (props.entries.length === 0) {
    return null;
  }

  return (
    <div className={`cloud-sync-change-group${props.tone === "delete" ? " cloud-sync-change-group--delete" : ""}`}>
      <h3 className="cloud-sync-change-group-title">
        {props.title}
        <span className="cloud-sync-change-group-count">{props.entries.length}</span>
      </h3>
      <ul className="cloud-sync-change-list">
        {props.entries.map((entry) => (
          <li key={`${entry.kind}-${entry.slotId}`} className="cloud-sync-change-item">
            {entry.label}
          </li>
        ))}
      </ul>
    </div>
  );
}

function CloudSyncChangeReportView(props: { report: CloudSyncSessionReportDto | null | undefined }): JSX.Element | null {
  const report = props.report;
  if (!report) {
    return null;
  }

  const hasChanges =
    report.hasChanges === true
    || report.pulledDeletions.length > 0
    || report.pulledItems.length > 0
    || report.pushedDeletions.length > 0
    || report.pushedItems.length > 0;

  if (!hasChanges) {
    return <p className="cloud-sync-muted">本次同步没有收藏增删改。</p>;
  }

  return (
    <div className="cloud-sync-change-report">
      <CloudSyncChangeList title="从云端删除" entries={report.pulledDeletions} tone="delete" />
      <CloudSyncChangeList title="上传删除到云端" entries={report.pushedDeletions} tone="delete" />
      <CloudSyncChangeList title="从云端合并" entries={report.pulledItems} />
      <CloudSyncChangeList title="上传到云端" entries={report.pushedItems} />
    </div>
  );
}

function CloudSyncLogView(props: { entries: CloudSyncLogEntryDto[]; logFilePath?: string }): JSX.Element {
  if (props.entries.length === 0) {
    return <p className="cloud-sync-muted">尚无同步日志。执行「同步收藏」或启动上传后会在此显示。</p>;
  }

  return (
    <>
      {props.logFilePath ? (
        <p className="cloud-sync-log-path" title={props.logFilePath}>
          日志文件：{props.logFilePath}
        </p>
      ) : null}
      <div className="cloud-sync-log-view" role="log" aria-live="polite">
        {props.entries.map((entry, index) => {
          const level = entry.level?.toLowerCase() ?? "info";
          const phase = entry.phase ? `[${entry.phase}] ` : "";
          const slot = entry.slotId ? ` · ${entry.slotId}` : "";
          return (
            <div key={`${entry.utc}-${index}`} className={`cloud-sync-log-line cloud-sync-log-line--${level}`}>
              <span className="cloud-sync-log-time">{formatLogTime(entry.utc)}</span>
              <span className="cloud-sync-log-level">{LOG_LEVEL_LABELS[level] ?? level}</span>
              <span className="cloud-sync-log-message">
                {phase}
                {entry.message}
                {slot}
              </span>
            </div>
          );
        })}
      </div>
    </>
  );
}

export type CloudSyncPageProps = {
  /** Render inside super-panel host; title bar owns the page title. */
  embedInPanelHost?: boolean;
};

export function CloudSyncPage({ embedInPanelHost = false }: CloudSyncPageProps): JSX.Element {
  const { showToast } = useToast();
  const [loadingStatus, setLoadingStatus] = useState(true);
  const [busyAction, setBusyAction] = useState<BusyAction>("");
  const [progress, setProgress] = useState<FavorCloudSyncProgressResponse | null>(null);
  const [operationStartedAt, setOperationStartedAt] = useState(0);
  const [elapsedMs, setElapsedMs] = useState(0);
  const [status, setStatus] = useState<FavorCloudSyncStatusResponse | null>(null);
  const [probe, setProbe] = useState<HealthCloudSyncProbeResponse | null>(null);
  const [lastResult, setLastResult] = useState<string>("");
  const [lastChangeReport, setLastChangeReport] = useState<CloudSyncSessionReportDto | null>(null);
  const [syncLogs, setSyncLogs] = useState<CloudSyncLogEntryDto[]>([]);
  const [logFilePath, setLogFilePath] = useState("");

  const refreshLogs = useCallback(async () => {
    try {
      const response = await clipApi.getFavorCloudSyncLogs(200);
      setSyncLogs(response.entries ?? []);
      setLogFilePath(response.logFilePath ?? "");
    } catch {
      // Keep previous log tail when refresh fails.
    }
  }, []);

  const refresh = useCallback(async () => {
    setBusyAction((prev) => (prev === "" ? "refresh" : prev));
    setLoadingStatus(true);
    try {
      const [nextStatus, nextProbe] = await Promise.all([
        clipApi.getFavorCloudSyncStatus(),
        clipApi.getCloudSyncProbe()
      ]);
      setStatus(nextStatus);
      setProbe(nextProbe);
      await refreshLogs();
    } catch (err) {
      showToast({ kind: "error", message: (err as Error).message || "读取同步状态失败" });
    } finally {
      setLoadingStatus(false);
      setBusyAction((prev) => (prev === "refresh" ? "" : prev));
    }
  }, [refreshLogs, showToast]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  useEffect(() => {
    return onBridgeEvent("favorCloudSyncProgress", (data) => {
      const next = normalizeCloudSyncProgressPayload(data);
      if (next) {
        setProgress(next);
      }
    });
  }, []);

  useEffect(() => {
    if (!busyAction) {
      setProgress(null);
      setOperationStartedAt(0);
      setElapsedMs(0);
      return;
    }

    const startedAt = Date.now();
    setOperationStartedAt(startedAt);
    setElapsedMs(0);

    const tick = window.setInterval(() => {
      setElapsedMs(Date.now() - startedAt);
    }, 250);

    return () => {
      window.clearInterval(tick);
    };
  }, [busyAction]);

  useEffect(() => {
    if (busyAction !== "sync" && busyAction !== "cleanup" && busyAction !== "purge") {
      return;
    }

    let cancelled = false;
    const poll = async (): Promise<void> => {
      try {
        const [next, logs] = await Promise.all([
          clipApi.getFavorCloudSyncProgress(),
          clipApi.getFavorCloudSyncLogs(200)
        ]);
        if (!cancelled) {
          setProgress(next);
          setSyncLogs(logs.entries ?? []);
          setLogFilePath(logs.logFilePath ?? "");
        }
      } catch {
        // Ignore transient poll errors while the operation is running.
      }
    };

    void poll();
    const timer = window.setInterval(() => void poll(), 300);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [busyAction]);

  const runSync = useCallback(async () => {
    if (busyAction) {
      return;
    }
    setBusyAction("sync");
    setProgress(null);
    try {
      const result: FavorCloudSyncResultResponse = await clipApi.syncFavorCloud();
      setLastChangeReport(result.changeReport ?? null);
      const detailSummary = result.changeReport?.summary?.trim();
      setLastResult(
        detailSummary && detailSummary.length > 0
          ? `${result.message || (result.success ? "云同步完成" : "云同步未完成")}\n${detailSummary}`
          : result.message || (result.success ? "云同步完成" : "云同步未完成")
      );
      if (result.success) {
        showToast({
          kind: "success",
          message: result.changeReport?.summary?.trim() || result.message || "云同步完成"
        });
      } else {
        showToast({ kind: "error", message: result.message || "云同步未完成" });
      }
      await refresh();
    } catch (err) {
      showToast({ kind: "error", message: (err as Error).message || "云同步失败" });
    } finally {
      setBusyAction("");
      void refreshLogs();
    }
  }, [busyAction, refresh, refreshLogs, showToast]);

  const runCleanup = useCallback(async () => {
    if (busyAction) {
      return;
    }
    const confirmed = window.confirm(
      "整理「已删除收藏」在云端的同步残留（不占正常收藏）。\n\n" +
        "一般不用点：删收藏后照常点「同步收藏」即可。\n" +
        "只有云端 manifest 长期堆积大量删除记录时才需要。\n\n" +
        "确定继续？"
    );
    if (!confirmed) {
      return;
    }
    setBusyAction("cleanup");
    setProgress(null);
    try {
      const result: FavorCloudCleanupResultResponse = await clipApi.cleanupFavorCloud();
      const summary =
        result.message ||
        `清理完成：上传删除 ${result.deletionsPushed} 条，清理云端已删除 ${result.orphansRemoved} 条，整理本地记录 ${result.localMetaPurged} 条`;
      setLastResult(summary);
      if (result.success) {
        showToast({ kind: "success", message: summary });
      } else {
        showToast({ kind: "error", message: summary });
      }
      await refresh();
    } catch (err) {
      showToast({ kind: "error", message: (err as Error).message || "云端清理失败" });
    } finally {
      setBusyAction("");
    }
  }, [busyAction, refresh, showToast]);

  const runPurgeCloud = useCallback(async () => {
    if (busyAction) {
      return;
    }
    const confirmed = window.confirm(
      "【开发】将删除 Quicker 云端全部收藏同步数据：\n" +
        "• 清空 manifest 中所有 cea.favor.* 条目\n" +
        "• 删除对应 cloud data\n" +
        "• 清理本地 favor 同步 meta\n\n" +
        "不会删除本机收藏数据库，也不会动 cea.config.*。\n" +
        "清空后请再点「同步收藏」重新上传。确定继续？"
    );
    if (!confirmed) {
      return;
    }
    setBusyAction("purge");
    setProgress(null);
    try {
      const result: FavorCloudPurgeResultResponse = await clipApi.purgeFavorCloud();
      const summary =
        result.message ||
        `已清空云端收藏同步：manifest ${result.manifestSlotsRemoved} 条，数据 ${result.dataKeysDeleted} 条`;
      setLastResult(summary);
      if (result.success) {
        showToast({ kind: "success", message: summary });
      } else {
        showToast({ kind: "error", message: summary });
      }
      await refresh();
    } catch (err) {
      showToast({ kind: "error", message: (err as Error).message || "清空云端收藏失败" });
    } finally {
      setBusyAction("");
    }
  }, [busyAction, refresh, showToast]);

  const rpcConnected = status?.rpcConnected === true;
  const cloudSyncHostEnabled = status?.cloudSyncHostEnabled !== false;
  const folderTransport = status?.backend === "tauri-folder" || probe?.backend === "tauri-folder";
  const syncActionsEnabled = (rpcConnected || folderTransport) && cloudSyncHostEnabled;
  const syncStatus = status?.status;
  const pageBusy = busyAction !== "";

  return (
    <div className={["app", "cloud-sync-page", embedInPanelHost ? "cloud-sync-page--panel-embed" : ""].filter(Boolean).join(" ")}>
      <div className="cloud-sync-page-panel">
        {embedInPanelHost ? null : (
          <header className="cloud-sync-page-header">
            <div className="cloud-sync-page-heading">
              <ClipListItemFaIcon glyph={faLightCloud} size={22} className="cloud-sync-page-heading-icon" />
              <div>
                <h1 className="cloud-sync-page-title">云同步</h1>
                <p className="cloud-sync-page-subtitle">
                  手动点「同步收藏」才会从云端拉取；启动时仅上传本机未同步的改动，不会主动拉取。
                </p>
              </div>
            </div>
            <CloudSyncActionButton
              label="刷新状态"
              hint="重新检查 Quicker 是否已连接，以及云端收藏列表情况"
              glyph={faLightRedo}
              variant="ghost"
              busy={busyAction === "refresh"}
              disabled={pageBusy && busyAction !== "refresh"}
              onClick={() => void refresh()}
            />
          </header>
        )}

        {embedInPanelHost ? (
          <div className="cloud-sync-actions cloud-sync-actions--toolbar cloud-sync-actions--panel-top">
            <CloudSyncActionButton
              label="刷新状态"
              hint="重新检查 Quicker 是否已连接，以及云端收藏列表情况"
              glyph={faLightRedo}
              variant="ghost"
              busy={busyAction === "refresh"}
              disabled={pageBusy && busyAction !== "refresh"}
              onClick={() => void refresh()}
            />
          </div>
        ) : null}

        <div className="cloud-sync-actions cloud-sync-actions--toolbar">
          <CloudSyncActionButton
            label="同步收藏"
            hint="读取云端 manifest，拉取并合并云端较新的条目，再上传本机改动并更新 manifest"
            glyph={faLightSync}
            variant="primary"
            busy={busyAction === "sync"}
            disabled={!syncActionsEnabled || pageBusy}
            onClick={() => void runSync()}
          />
          <CloudSyncActionButton
            label="整理删除记录"
            hint="清理云端 manifest 里已删除收藏的占位；不删正在使用的收藏。删收藏后一般直接「同步收藏」即可"
            glyph={faLightBroom}
            variant="ghost"
            busy={busyAction === "cleanup"}
            disabled={!syncActionsEnabled || pageBusy}
            onClick={() => void runCleanup()}
          />
          {import.meta.env.DEV ? (
            <CloudSyncActionButton
              label="清空云端收藏"
              hint="【开发】删除 Quicker 云端全部收藏同步 manifest 与 data（不删本机收藏）"
              glyph={faLightTrashAlt}
              variant="danger"
              busy={busyAction === "purge"}
              disabled={!syncActionsEnabled || pageBusy}
              onClick={() => void runPurgeCloud()}
            />
          ) : null}
        </div>

        {busyAction ? (
          <CloudSyncProgressPanel
            busyAction={busyAction}
            progress={progress}
            elapsedMs={operationStartedAt > 0 ? elapsedMs : 0}
          />
        ) : null}

        <SectionCard title="连接与状态" id="cloud-sync-status-heading">
          {loadingStatus && !status ? (
            <p className="cloud-sync-muted">正在读取…</p>
          ) : !cloudSyncHostEnabled ? (
            <div className="cloud-sync-alert cloud-sync-alert--warn">
              <strong>云同步已禁用</strong>
              <p>{status?.cloudSyncDisabledReason ?? status?.hint ?? "DEBUG 数据目录与 Release 不一致。"}</p>
            </div>
          ) : !rpcConnected && !folderTransport ? (
            <div className="cloud-sync-alert cloud-sync-alert--warn">
              <strong>Quicker 未连接</strong>
              <p>{status?.hint ?? "请先启动 Quicker 并运行剪贴板动作（CeaCore_Run）。"}</p>
            </div>
          ) : status?.error ? (
            <div className="cloud-sync-alert cloud-sync-alert--error">
              <strong>读取失败</strong>
              <p>{status.error}</p>
            </div>
          ) : (
            <>
              <StatRow
                label="Quicker RPC"
                value={rpcConnected ? "已连接" : "未连接"}
                hint={folderTransport ? "Tauri 使用独立文件夹传输，不走 Quicker 云同步" : undefined}
              />
              {folderTransport ? <StatRow label="传输" value="独立文件夹" hint={status?.hint} /> : null}
              <StatRow
                label="自动上传"
                value={status?.autoSyncEnabled === false ? "已关闭" : "已开启"}
              />
              <StatRow
                label="上次启动上传"
                value={formatLastSync(status?.lastAutoSyncUtc)}
              />
              <StatRow
                label="汇总状态"
                value={formatStatusKind(syncStatus?.status)}
                hint={syncStatus?.message}
              />
              <div className="cloud-sync-stat-grid">
                <div className="cloud-sync-stat-chip">
                  <ClipListItemFaIcon glyph={faLightCloudUpload} size={16} className="cloud-sync-stat-chip-icon" />
                  <span className="cloud-sync-stat-chip-label">本机</span>
                  <strong>{syncStatus?.localCount ?? "—"}</strong>
                </div>
                <div className="cloud-sync-stat-chip">
                  <ClipListItemFaIcon glyph={faLightCloudDownload} size={16} className="cloud-sync-stat-chip-icon" />
                  <span className="cloud-sync-stat-chip-label">云端</span>
                  <strong>{syncStatus?.cloudCount ?? "—"}</strong>
                </div>
              </div>
              {syncStatus?.message ? (
                <p className="cloud-sync-status-message">{syncStatus.message}</p>
              ) : null}
            </>
          )}
        </SectionCard>

        <SectionCard title="云端探测" id="cloud-sync-probe-heading">
          {!probe ? (
            <p className="cloud-sync-muted">—</p>
          ) : folderTransport || probe.folderReady ? (
            <>
              <StatRow label="传输" value="独立文件夹" />
              <StatRow label="云同步支持" value={probe.cloudSyncSupported ? "是" : "否"} />
              <StatRow label="Manifest" value={probe.manifestFound ? "已找到" : "空"} />
              <StatRow label="Manifest 大小" value={probe.manifestLength ?? 0} />
              {probe.registeredSlots && probe.registeredSlots.length > 0 ? (
                <StatRow label="已注册 slot" value={probe.registeredSlots.join(", ")} />
              ) : null}
              {probe.hint ? <p className="cloud-sync-muted">{probe.hint}</p> : null}
            </>
          ) : !probe.rpcConnected ? (
            <p className="cloud-sync-muted">{probe.hint ?? "RPC 未连接"}</p>
          ) : (
            <>
              <StatRow label="Protocol" value={probe.protocolVersion ?? "—"} />
              <StatRow
                label="云同步支持"
                value={probe.cloudSyncSupported ? "是" : "否（需 protocol ≥ 8）"}
              />
              <StatRow label="Manifest" value={probe.manifestFound ? "已找到" : "空"} />
              <StatRow label="Manifest 大小" value={probe.manifestLength ?? 0} />
              {probe.cloudError ? (
                <p className="cloud-sync-status-message cloud-sync-status-message--warn">{probe.cloudError}</p>
              ) : null}
              {probe.hint ? <p className="cloud-sync-muted">{probe.hint}</p> : null}
            </>
          )}
        </SectionCard>

        <SectionCard title="同步日志" id="cloud-sync-log-heading">
          <CloudSyncLogView entries={syncLogs} logFilePath={logFilePath} />
        </SectionCard>

        <SectionCard title="说明" id="cloud-sync-help-heading">
          <ul className="cloud-sync-help-list">
            <li>
              <ClipListItemFaIcon glyph={faLightCloudDownload} size={13} className="cloud-sync-help-icon" />
              <span>
                <strong>同步收藏</strong>：① 读云端 manifest ② 比对后拉取、合并 ③ 上传本机改动。删/改/换设备后点一次即可。
              </span>
            </li>
            <li>
              <ClipListItemFaIcon glyph={faLightCloud} size={13} className="cloud-sync-help-icon" />
              <span>
                <strong>自动上传</strong>：启动时若有本机未上传改动会上传一次；之后仅在你编辑收藏后延迟上传。不会自动从云端拉取。
              </span>
            </li>
            {import.meta.env.DEV ? (
              <li>
                <ClipListItemFaIcon glyph={faLightTrashAlt} size={13} className="cloud-sync-help-icon" />
                <span>
                  <strong>清空云端收藏</strong>（开发构建）：重置 Quicker 云端 favor 同步数据，便于测试。
                </span>
              </li>
            ) : null}
          </ul>
        </SectionCard>

        {lastResult || lastChangeReport ? (
          <section className="cloud-sync-card cloud-sync-card--result" aria-live="polite">
            <h2 className="cloud-sync-card-title">最近操作</h2>
            {lastResult ? <p className="cloud-sync-result-text">{lastResult}</p> : null}
            <CloudSyncChangeReportView report={lastChangeReport} />
          </section>
        ) : null}
      </div>
    </div>
  );
}
