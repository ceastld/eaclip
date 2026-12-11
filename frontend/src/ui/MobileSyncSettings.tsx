import { useCallback, useEffect, useRef, useState, type JSX } from "react";
import { onBridgeEvent } from "../bridge/hostClient";
import { mobileSyncApi, type MobileSyncConfig, type MobileSyncInvitation, type MobileSyncStatus } from "../core/mobileSyncApi";
import { SettingsFieldHelpHint } from "./SettingsFieldHelpHint";

function message(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function SyncSwitch({ label, description, checked, disabled, onChange }: {
  label: string;
  description: string;
  checked: boolean;
  disabled: boolean;
  onChange: (checked: boolean) => void;
}): JSX.Element {
  return (
    <div className="settings-setting-row">
      <div className="settings-setting-stack-top">
        <div className="settings-setting-title-col">
          <div className="settings-setting-title-inner">
            <span className="settings-setting-title">{label}</span>
            <SettingsFieldHelpHint description={description} label={label} />
          </div>
        </div>
        <div className="settings-setting-control">
          <button type="button" role="switch" aria-label={label} aria-checked={checked}
            className={`settings-switch ${checked ? "is-on" : ""}`} disabled={disabled}
            onClick={() => onChange(!checked)}>
            <span className="settings-switch-thumb" aria-hidden="true" />
          </button>
        </div>
      </div>
    </div>
  );
}

/** Rust-only category; SettingsPage owns its navigation and shell. */
export function MobileSyncSettings(): JSX.Element {
  const [status, setStatus] = useState<MobileSyncStatus | null>(null);
  const [invitation, setInvitation] = useState<MobileSyncInvitation | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const mounted = useRef(false);
  const busyRef = useRef(false);
  const requestId = useRef(0);
  const invitationText = invitation ? JSON.stringify(invitation, null, 2) : "";
  const textArea = useRef<HTMLTextAreaElement>(null);

  const refresh = useCallback(async (): Promise<void> => {
    const current = ++requestId.current;
    try {
      const next = await mobileSyncApi.getStatus();
      if (mounted.current && current === requestId.current) { setStatus(next); setError(""); }
    } catch (failure) {
      if (mounted.current && current === requestId.current) { setError(message(failure)); }
    } finally {
      if (mounted.current) { setLoading(false); }
    }
  }, []);

  useEffect(() => {
    mounted.current = true;
    void refresh();
    const off = onBridgeEvent("clipboardSyncChanged", (data) => {
      const next = data as Partial<MobileSyncStatus> | null;
      if (next && typeof next.enabled === "boolean" && Array.isArray(next.clients)) {
        ++requestId.current;
        setStatus(next as MobileSyncStatus);
      } else { void refresh(); }
    });
    return () => { mounted.current = false; ++requestId.current; off(); };
  }, [refresh]);

  const run = useCallback(async (action: () => Promise<void>): Promise<void> => {
    if (busyRef.current) { return; }
    busyRef.current = true;
    setBusy(true);
    setError("");
    setNotice("");
    try { await action(); }
    catch (failure) { if (mounted.current) { setError(message(failure)); } }
    finally {
      busyRef.current = false;
      if (mounted.current) { setBusy(false); }
    }
  }, []);

  const update = useCallback((config: MobileSyncConfig): void => {
    void run(async () => {
      const current = ++requestId.current;
      const next = await mobileSyncApi.updateConfig(config);
      if (mounted.current && current === requestId.current) { setStatus(next); }
      if (config.enabled === false && mounted.current) { setInvitation(null); }
    });
  }, [run]);

  const createInvitation = (): void => {
    void run(async () => {
      const next = await mobileSyncApi.getInvitation();
      if (mounted.current) { setInvitation(next); }
    });
  };

  const copyInvitation = (): void => {
    void run(async () => {
      try {
        if (!navigator.clipboard) { throw new Error("Clipboard API unavailable."); }
        await navigator.clipboard.writeText(invitationText);
        if (mounted.current) { setNotice("邀请已复制，在手机端粘贴并配对。"); }
      } catch {
        textArea.current?.focus();
        textArea.current?.select();
        if (mounted.current) { setNotice("邀请已选中，请按 Ctrl+C 复制。"); }
      }
    });
  };

  return (
    <div className="settings-flow" aria-busy={loading || busy}>
      <section className="settings-user-intro" aria-labelledby="mobile-sync-heading">
        <h3 id="mobile-sync-heading" className="settings-user-intro-title">手机剪贴板同步</h3>
        <p className="settings-user-intro-lead">与同一局域网内的 Android 手机同步普通文本和静态图片。新内容会更新当前剪贴板；重连的旧内容保留接收记录，不自动覆盖。</p>
        <p className="settings-user-intro-lead">手机后台自动读取需要 Shizuku 授权；手机重启后需要恢复 Shizuku 服务。未授权或服务停止时，仍可在手机应用前台读取或通过系统分享发送。</p>
      </section>
      {loading ? <p className="settings-loading" role="status">正在读取同步设置…</p> : null}
      {error || status?.error ? <div className="settings-load-error" role="alert"><p className="settings-placeholder">{error || status?.error}</p></div> : null}
      {status ? (
        <>
          <section className="settings-flow-list" aria-label="同步方向">
            <SyncSwitch label="启用手机同步" description="允许已配对手机通过局域网连接电脑。关闭后停止剪贴板同步。"
              checked={status.enabled} disabled={busy} onChange={(enabled) => update({ enabled })} />
            <SyncSwitch label="电脑 → 手机" description="电脑复制普通文本或静态 PNG/JPEG 图片时，发送给已连接的手机。"
              checked={status.sendEnabled} disabled={busy || !status.enabled} onChange={(sendEnabled) => update({ sendEnabled })} />
            <SyncSwitch label="手机 → 电脑" description="接收手机复制或分享的内容。传输期间的新复制优先，迟到图片不会覆盖它。"
              checked={status.receiveEnabled} disabled={busy || !status.enabled} onChange={(receiveEnabled) => update({ receiveEnabled })} />
          </section>
          <p className="settings-user-intro-lead" role="status">
            {status.enabled ? (status.listenerRunning ? "同步已开启，连接服务就绪。" : "同步已开启，连接服务准备中。") : "同步已关闭。"}
            {status.enabled && !status.sendEnabled && !status.receiveEnabled ? "请选择至少一个同步方向。" : ""}
          </p>
          <section className="settings-group" aria-label="手机配对">
            <h3>手机配对</h3>
            <div className="settings-folder-row">
              <button type="button" className="settings-folder-browse" disabled={busy || !status.enabled} onClick={createInvitation}>
                {invitation ? "重新获取邀请" : "生成配对邀请"}
              </button>
              <button type="button" className="settings-folder-browse" disabled={busy || loading} onClick={() => void refresh()}>刷新状态</button>
            </div>
            {invitation ? (
              <div className="settings-field" style={{ marginTop: 10 }}>
                <label htmlFor="mobile-sync-invitation">在手机端导入以下邀请。配对码 5 分钟内有效，成功配对后会更新。</label>
                {invitation.httpsUrls && invitation.httpsUrls.length > 1 ? (
                  <div className="settings-folder-row">
                    <label htmlFor="mobile-sync-address">电脑地址</label>
                    <select id="mobile-sync-address" className="settings-control-input" value={invitation.httpsUrl}
                      onChange={(event) => setInvitation({ ...invitation, httpsUrl: event.target.value })}>
                      {invitation.httpsUrls.map((url) => <option key={url} value={url}>{url}</option>)}
                    </select>
                  </div>
                ) : null}
                <p className="settings-user-intro-lead">选择手机能访问的同一局域网地址；127.0.0.1 仅用于 ADB 转发测试。</p>
                <textarea ref={textArea} id="mobile-sync-invitation" readOnly value={invitationText}
                  className="settings-control-input settings-control-stretch" spellCheck={false}
                  style={{ minHeight: 120, width: "100%", resize: "vertical", boxSizing: "border-box" }} />
                <div className="settings-folder-row">
                  <button type="button" className="settings-folder-browse" disabled={busy} onClick={copyInvitation}>复制邀请</button>
                  <span className="settings-user-intro-lead">配对码：{invitation.pairCode}</span>
                </div>
              </div>
            ) : null}
          </section>
          <section className="settings-group" aria-label="已配对手机">
            <h3>已配对手机</h3>
            {status.clients.length === 0 ? <p className="settings-user-intro-lead">尚未配对手机。启用同步后生成邀请，在手机端完成配对。</p> : null}
            <div className="settings-flow-list">
              {status.clients.map((client) => (
                <div className="settings-setting-row" key={client.deviceId}>
                  <div className="settings-setting-stack-top">
                    <div className="settings-setting-title-col">
                      <span className="settings-setting-title">{client.name || "Android 手机"}</span>
                      <div className="settings-setting-desc">{client.lastSeen ? `最近连接：${new Date(client.lastSeen).toLocaleString()}` : "尚未连接"}</div>
                    </div>
                    <div className="settings-setting-control">
                      <button type="button" className="settings-folder-browse" disabled={busy} onClick={() => void run(async () => {
                        await mobileSyncApi.forgetClient(client.deviceId);
                        await refresh();
                      })}>移除</button>
                    </div>
                  </div>
                </div>
              ))}
            </div>
          </section>
          <p className="settings-user-intro-lead">支持原始文本、PNG 和 JPEG；图片最大 {Math.round(status.limits.maxImageBytes / 1024 / 1024)} MiB。不支持文件同步。</p>
        </>
      ) : !loading ? <button type="button" className="settings-folder-browse" disabled={busy} onClick={() => void refresh()}>重新读取</button> : null}
      {notice ? <p className="settings-user-intro-lead" role="status" aria-live="polite">{notice}</p> : null}
    </div>
  );
}
