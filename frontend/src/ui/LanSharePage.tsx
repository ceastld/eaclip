import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent
} from "react";
import { onBridgeEvent } from "../bridge/hostClient";
import { clipApi } from "../core/apiClient";
import {
  lanShareApi,
  type LanAttachment,
  type LanConversation,
  type LanMessage,
  type LanPeer,
  type LanShareStatus
} from "../core/lanShareApi";
import { isLocalImageFilePath } from "../core/localImagePath";
import { DesignIcon } from "./DesignIcon";
import { useToast } from "./ToastHost";

const STATUS_LABELS: Record<string, string> = {
  queued: "等待发送",
  sending: "发送中",
  delivered: "已送达",
  partial: "部分送达",
  failed: "发送失败",
  received: "已接收",
  staged: "已暂存",
  canceled: "已取消"
};

function formatBytes(value: number): string {
  if (value < 1024) return `${value} B`;
  if (value < 1024 * 1024) return `${(value / 1024).toFixed(1)} KB`;
  if (value < 1024 * 1024 * 1024) return `${(value / 1024 / 1024).toFixed(1)} MB`;
  return `${(value / 1024 / 1024 / 1024).toFixed(1)} GB`;
}

function formatTime(value: string | null): string {
  if (!value) return "";
  const date = new Date(value);
  return Number.isNaN(date.getTime())
    ? ""
    : date.toLocaleString(undefined, { month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit" });
}

function fileName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

function isImageAttachment(attachment: LanAttachment): boolean {
  return attachment.mimeType.toLowerCase().startsWith("image/") && isLocalImageFilePath(attachment.name);
}

function messagePreview(message: LanMessage): string {
  if (message.text.trim()) return message.text;
  if (message.attachments.length === 1) {
    return isImageAttachment(message.attachments[0])
      ? "[图片]"
      : `[文件] ${message.attachments[0].name}`;
  }
  return message.attachments.length > 1 ? `[${message.attachments.length} 个文件]` : "";
}

function pushedMessage(data: unknown): LanMessage | null {
  if (!data || typeof data !== "object") return null;
  const candidate = (data as { message?: unknown }).message;
  if (!candidate || typeof candidate !== "object") return null;
  const message = candidate as Partial<LanMessage>;
  return typeof message.id === "string"
    && typeof message.conversationId === "string"
    && Array.isArray(message.attachments)
    && Array.isArray(message.deliveries)
      ? message as LanMessage
      : null;
}

type LanAttachmentViewProps = {
  attachment: LanAttachment;
  disabled: boolean;
  onOpen: () => void;
  onReveal: () => void;
  onPreview?: () => void;
};

function LanAttachmentView({ attachment, disabled, onOpen, onReveal, onPreview }: LanAttachmentViewProps): JSX.Element {
  const [previewFailed, setPreviewFailed] = useState(false);
  const showImage = isImageAttachment(attachment) && !previewFailed;

  if (showImage) {
    return (
      <div className="lan-share-image-attachment">
        <button
          type="button"
          className="lan-share-image-preview"
          disabled={disabled}
          aria-label={`查看 ${attachment.name}`}
          onClick={onPreview ?? onOpen}
        >
          <img
            src={clipApi.localImageUrl(attachment.localPath)}
            alt={attachment.name}
            loading="lazy"
            draggable={false}
            onError={() => setPreviewFailed(true)}
          />
        </button>
        <div className="lan-share-attachment-caption">
          <span title={attachment.name}>{attachment.name}</span>
          <small>{formatBytes(attachment.sizeBytes)}</small>
          <button type="button" disabled={disabled} onClick={onReveal}>定位</button>
        </div>
      </div>
    );
  }

  return (
    <div className="lan-share-attachment">
      <i aria-hidden="true">↗</i>
      <div><strong>{attachment.name}</strong><span>{formatBytes(attachment.sizeBytes)}</span></div>
      <button type="button" disabled={disabled} onClick={onOpen}>打开</button>
      <button type="button" disabled={disabled} onClick={onReveal}>定位</button>
    </div>
  );
}

function messageProgress(message: LanMessage): number | null {
  const total = message.deliveries.reduce((sum, item) => sum + item.totalBytes, 0);
  if (total <= 0) return null;
  const transferred = message.deliveries.reduce((sum, item) => sum + item.transferredBytes, 0);
  return Math.min(100, Math.round((transferred / total) * 100));
}

function messageStatusLabel(message: LanMessage): string {
  const label = STATUS_LABELS[message.status] ?? message.status;
  if (message.direction !== "outgoing" || message.deliveries.length <= 1) return label;
  const delivered = message.deliveries.filter((item) => item.status === "delivered").length;
  return `${label} ${delivered}/${message.deliveries.length}`;
}

function upsertMessage(current: LanMessage[], next: LanMessage): LanMessage[] {
  const index = current.findIndex((item) => item.id === next.id);
  if (index < 0) return [...current, next];

  const updated = [...current];
  updated[index] = next;
  return updated;
}

export function LanSharePage(): JSX.Element {
  const { showToast } = useToast();
  const [status, setStatus] = useState<LanShareStatus | null>(null);
  const [peers, setPeers] = useState<LanPeer[]>([]);
  const [conversations, setConversations] = useState<LanConversation[]>([]);
  const [selectedId, setSelectedId] = useState("all");
  const [messages, setMessages] = useState<LanMessage[]>([]);
  const [selection, setSelection] = useState<Set<string> | null>(null);
  const [text, setText] = useState("");
  const [files, setFiles] = useState<string[]>([]);
  const [pairCodes, setPairCodes] = useState<Record<string, string>>({});
  const [alias, setAlias] = useState("");
  const [port, setPort] = useState("28766");
  const [busy, setBusy] = useState("");
  const [showDevices, setShowDevices] = useState(false);
  const [showAttachMenu, setShowAttachMenu] = useState(false);
  const [imagePreview, setImagePreview] = useState<LanAttachment | null>(null);
  const refreshTimerRef = useRef<number | null>(null);
  const refreshShellRef = useRef(false);
  const selectedIdRef = useRef(selectedId);
  const conversationsRequestRef = useRef(0);
  const messagesRequestRef = useRef(0);
  const messagesScrollRef = useRef<HTMLDivElement | null>(null);
  const followLatestMessageRef = useRef(true);
  const scrollAfterConversationLoadRef = useRef(true);
  const attachMenuRef = useRef<HTMLDivElement | null>(null);

  const selectConversation = (id: string): void => {
    if (selectedIdRef.current === id) return;
    selectedIdRef.current = id;
    setSelectedId(id);
    setMessages([]);
    setSelection(null);
    followLatestMessageRef.current = true;
    scrollAfterConversationLoadRef.current = true;
  };

  const selectedConversation = useMemo(
    () => conversations.find((item) => item.id === selectedId),
    [conversations, selectedId]
  );

  const loadShell = useCallback(async () => {
    const [nextStatus, nextPeers, nextConversations] = await Promise.all([
      lanShareApi.getStatus(),
      lanShareApi.listPeers(),
      lanShareApi.listConversations()
    ]);
    setStatus(nextStatus);
    setAlias(nextStatus.deviceAlias);
    setPort(String(nextStatus.port));
    setPeers(nextPeers);
    setConversations(nextConversations);
  }, []);

  const loadMessages = useCallback(async (conversationId: string) => {
    const requestId = ++messagesRequestRef.current;
    const next = await lanShareApi.listMessages(conversationId);
    if (requestId !== messagesRequestRef.current || selectedIdRef.current !== conversationId) return;

    setMessages(next);
    setSelection((current) => {
      if (!current || !next.length) return null;
      const kept = next.filter((message) => current.has(message.id));
      return kept.length === current.size ? current : new Set(kept.map((message) => message.id));
    });
    if (next.some((message) => message.direction === "incoming" && !message.isRead)) {
      await lanShareApi.markRead(conversationId);
      if (selectedIdRef.current === conversationId) {
        setConversations((current) => current.map((item) => (
          item.id === conversationId ? { ...item, unreadCount: 0 } : item
        )));
      }
    }
  }, []);

  const loadConversations = useCallback(async () => {
    const requestId = ++conversationsRequestRef.current;
    const next = await lanShareApi.listConversations();
    if (requestId === conversationsRequestRef.current) {
      setConversations(next);
    }
  }, []);

  const refreshChat = useCallback(async () => {
    const conversationId = selectedIdRef.current;
    await Promise.all([loadConversations(), loadMessages(conversationId)]);
  }, [loadConversations, loadMessages]);

  useEffect(() => {
    void loadShell().catch((error: Error) => {
      showToast({ kind: "error", title: "局域网互传", message: error.message });
    });
  }, [loadShell, showToast]);

  useEffect(() => {
    void loadMessages(selectedId).catch((error: Error) => {
      showToast({ kind: "error", title: "读取消息失败", message: error.message });
    });
  }, [loadMessages, selectedId, showToast]);

  useEffect(() => {
    const refresh = (includeShell: boolean): void => {
      refreshShellRef.current ||= includeShell;
      if (refreshTimerRef.current !== null) return;
      refreshTimerRef.current = window.setTimeout(() => {
        refreshTimerRef.current = null;
        const shouldLoadShell = refreshShellRef.current;
        refreshShellRef.current = false;
        const tasks: Promise<unknown>[] = [refreshChat()];
        if (shouldLoadShell) tasks.push(loadShell());
        void Promise.all(tasks).catch(() => undefined);
      }, 24);
    };
    const offShare = onBridgeEvent("lan.share.changed", (data) => {
      const next = pushedMessage(data);
      if (next) {
        if (selectedIdRef.current === next.conversationId) {
          setMessages((current) => upsertMessage(current, next));
        }
        setConversations((current) => current.map((conversation) => (
          conversation.id === next.conversationId
            ? {
                ...conversation,
                lastMessage: messagePreview(next),
                lastMessageAtUtc: next.createdAtUtc,
                unreadCount: next.direction === "incoming" && selectedIdRef.current !== next.conversationId
                  ? conversation.unreadCount + 1
                  : conversation.unreadCount
              }
            : conversation
        )));
      }
      refresh(false);
    });
    const offPeers = onBridgeEvent("lan.peers.changed", () => refresh(true));
    return () => {
      offShare();
      offPeers();
      if (refreshTimerRef.current !== null) window.clearTimeout(refreshTimerRef.current);
    };
  }, [loadShell, refreshChat]);

  useEffect(() => {
    const refreshWhenVisible = (): void => {
      if (document.visibilityState !== "hidden") {
        void refreshChat().catch(() => undefined);
      }
    };
    const interval = window.setInterval(refreshWhenVisible, 750);
    window.addEventListener("focus", refreshWhenVisible);
    document.addEventListener("visibilitychange", refreshWhenVisible);
    return () => {
      window.clearInterval(interval);
      window.removeEventListener("focus", refreshWhenVisible);
      document.removeEventListener("visibilitychange", refreshWhenVisible);
    };
  }, [refreshChat]);

  useLayoutEffect(() => {
    const scrollArea = messagesScrollRef.current;
    if (!scrollArea) return;
    if (!scrollAfterConversationLoadRef.current && !followLatestMessageRef.current) return;

    scrollArea.scrollTop = scrollArea.scrollHeight;
    scrollAfterConversationLoadRef.current = false;
    followLatestMessageRef.current = true;
  }, [messages]);

  const trackMessageScroll = useCallback(() => {
    const scrollArea = messagesScrollRef.current;
    if (!scrollArea) return;
    const distanceToBottom = scrollArea.scrollHeight - scrollArea.scrollTop - scrollArea.clientHeight;
    followLatestMessageRef.current = distanceToBottom <= 72;
  }, []);

  useEffect(() => {
    if (!showAttachMenu) return;
    const closeOnOutsidePointer = (event: PointerEvent): void => {
      if (!attachMenuRef.current?.contains(event.target as Node)) {
        setShowAttachMenu(false);
      }
    };
    window.addEventListener("pointerdown", closeOnOutsidePointer);
    return () => window.removeEventListener("pointerdown", closeOnOutsidePointer);
  }, [showAttachMenu]);

  const run = useCallback(async (name: string, action: () => Promise<void>) => {
    setBusy(name);
    try {
      await action();
    } catch (error) {
      showToast({ kind: "error", title: "操作失败", message: (error as Error).message });
    } finally {
      setBusy("");
    }
  }, [showToast]);

  const updateConfig = useCallback(async (enabled: boolean) => {
    const parsedPort = Number.parseInt(port, 10);
    const next = await lanShareApi.updateConfig({
      enabled,
      deviceAlias: alias,
      port: Number.isFinite(parsedPort) ? parsedPort : status?.port ?? 28766,
      inboxFolder: status?.inboxFolder,
      maxIncomingFileSizeBytes: status?.maxIncomingFileSizeBytes,
      maxParallelDeliveries: status?.maxParallelDeliveries
    });
    setStatus(next);
    setAlias(next.deviceAlias);
    setPort(String(next.port));
  }, [alias, port, status]);

  const pickFiles = useCallback(async () => {
    const result = await clipApi.pickFiles();
    if (!result.cancelled) {
      setFiles((current) => [...new Set([...current, ...result.paths])]);
    }
    setShowAttachMenu(false);
  }, []);

  const pickImage = useCallback(async () => {
    const result = await clipApi.pickImageFile();
    if (!result.cancelled && result.path) {
      setFiles((current) => [...new Set([...current, result.path!])]);
    }
    setShowAttachMenu(false);
  }, []);

  const send = useCallback(async () => {
    if (selection || busy || (!text.trim() && files.length === 0)) return;
    await run("send", async () => {
      const sent = await lanShareApi.send({ conversationId: selectedId, text, filePaths: files });
      if (selectedIdRef.current === sent.conversationId) {
        setMessages((current) => upsertMessage(current, sent));
      }
      setConversations((current) => current.map((item) => (
        item.id === sent.conversationId
          ? { ...item, lastMessage: messagePreview(sent), lastMessageAtUtc: sent.createdAtUtc }
          : item
      )));
      setText("");
      setFiles([]);
      void refreshChat().catch(() => undefined);
    });
  }, [busy, files, refreshChat, run, selectedId, selection, text]);

  const handleComposerKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>): void => {
    if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      void send();
    }
  };

  const toggleMessage = (id: string): void => {
    setSelection((current) => {
      if (!current) return null;
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const selectAll = useCallback(() => {
    setSelection(new Set(messages.map((item) => item.id)));
  }, [messages]);

  const deleteMessages = useCallback((items: LanMessage[]): void => {
    if (busy || !items.length || items.some((item) => item.conversationId !== selectedId)) return;
    const pending = items.some((item) =>
      item.direction === "outgoing" && !["delivered", "canceled"].includes(item.status)
    );
    const prompt = `删除本机的 ${items.length} 条互传记录？\n文件、剪贴板历史和对方的记录会保留。删除后无法恢复。`
      + (pending ? "\n将停止排队和重试，并尝试取消正在进行的发送。已送达的内容无法撤回。" : "");
    if (!window.confirm(prompt)) return;
    const ids = items.map((item) => item.id);
    void run("delete", async () => {
      await lanShareApi.deleteMessages(selectedId, ids);
      if (selectedIdRef.current === selectedId) {
        setSelection(null);
        setMessages((current) => current.filter((item) => !ids.includes(item.id)));
      }
      void refreshChat().catch(() => undefined);
    });
  }, [busy, refreshChat, run, selectedId]);

  useEffect(() => {
    if (!showDevices && !showAttachMenu && !imagePreview && !selection) return;
    const handleKey = (event: globalThis.KeyboardEvent): void => {
      if (event.isComposing || event.repeat || event.defaultPrevented) return;
      if (event.key === "Escape") {
        if (imagePreview) setImagePreview(null);
        else if (showDevices || showAttachMenu) {
          setShowDevices(false);
          setShowAttachMenu(false);
        } else if (!busy) setSelection(null);
        return;
      }
      if (!selection || busy || showDevices || showAttachMenu || imagePreview || event.altKey || event.shiftKey) return;
      if (event.target instanceof HTMLElement && event.target !== document.body && !event.target.closest(".lan-share-thread")) return;
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "a") {
        event.preventDefault();
        selectAll();
      } else if (!event.ctrlKey && !event.metaKey && event.key === "Delete") {
        event.preventDefault();
        deleteMessages(messages.filter((item) => selection.has(item.id)));
      }
    };
    window.addEventListener("keydown", handleKey);
    return () => window.removeEventListener("keydown", handleKey);
  }, [busy, deleteMessages, imagePreview, messages, selectAll, selection, showAttachMenu, showDevices]);

  if (!status) {
    return <div className="lan-share-loading">正在读取局域网互传状态…</div>;
  }

  const pairedCount = peers.filter((peer) => peer.paired).length;

  return (
    <div className="lan-share-page">
      <header className="lan-share-header">
        <div className="lan-share-heading">
          <h1>局域网互传</h1>
          <span className={`lan-share-runtime${status.running ? " is-online" : status.error ? " is-error" : ""}`}>
            <i />
            {status.running ? "已连接" : status.enabled ? "连接异常" : "未开启"}
          </span>
        </div>
        <div className="lan-share-header-actions">
          <button type="button" className="lan-share-device-trigger" onClick={() => setShowDevices(true)}>
            设备
            {pairedCount > 0 ? <b>{pairedCount}</b> : null}
          </button>
          <label className="lan-share-enable" title={status.enabled ? "关闭局域网互传" : "开启局域网互传"}>
            <input
              type="checkbox"
              checked={status.enabled}
              disabled={busy !== ""}
              aria-label={status.enabled ? "关闭局域网互传" : "开启局域网互传"}
              onChange={(event) => void run("config", async () => {
                await updateConfig(event.target.checked);
                await loadShell();
              })}
            />
            <span aria-hidden="true"><i /></span>
          </label>
        </div>
      </header>

      {status.error ? <div className="lan-share-error">{status.error}</div> : null}

      {showDevices ? (
        <div className="lan-share-drawer-backdrop" onMouseDown={() => setShowDevices(false)}>
          <aside
            className="lan-share-drawer"
            role="dialog"
            aria-modal="true"
            aria-label="设备与连接设置"
            onMouseDown={(event) => event.stopPropagation()}
          >
            <header className="lan-share-drawer-header">
              <div>
                <strong>设备与连接</strong>
                <span>{pairedCount > 0 ? `已配对 ${pairedCount} 台设备` : "还没有配对设备"}</span>
              </div>
              <button type="button" className="lan-share-icon-button" aria-label="关闭" onClick={() => setShowDevices(false)}>×</button>
            </header>

            <div className="lan-share-drawer-body">
              <section className="lan-share-drawer-section">
                <div className="lan-share-section-title">
                  <span>本机</span>
                  <small>{status.deviceAlias}</small>
                </div>
                <div className="lan-share-identity-fields">
                  <label>
                    <span>设备名称</span>
                    <input value={alias} maxLength={64} onChange={(event) => setAlias(event.target.value)} />
                  </label>
                  <label>
                    <span>端口</span>
                    <input value={port} inputMode="numeric" onChange={(event) => setPort(event.target.value)} />
                  </label>
                  <button type="button" disabled={busy !== ""} onClick={() => void run("config", async () => {
                    await updateConfig(status.enabled);
                    await loadShell();
                  })}>保存</button>
                </div>
                <div className="lan-share-pair-code" title={`证书指纹：${status.certificateFingerprint}`}>
                  <div>
                    <span>配对码</span>
                    <strong>{status.enabled ? status.pairingCode.code : "—— ——"}</strong>
                  </div>
                  <button type="button" disabled={!status.enabled || busy !== ""} onClick={() => void run("code", async () => {
                    const code = await lanShareApi.refreshPairingCode();
                    setStatus((current) => current ? { ...current, pairingCode: code } : current);
                  })}>刷新</button>
                </div>
                <p className="lan-share-pair-hint">在另一台设备输入此代码完成配对</p>
              </section>

              <section className="lan-share-drawer-section lan-share-nearby">
                <div className="lan-share-section-title">
                  <span>附近设备</span>
                  <button type="button" disabled={!status.enabled || busy !== ""} onClick={() => void run("scan", async () => {
                    setPeers(await lanShareApi.discoverPeers());
                  })}>{busy === "scan" ? "扫描中…" : "重新扫描"}</button>
                </div>
                {peers.length === 0 ? <p className="lan-share-empty">暂未发现设备，请确认对方也已开启。</p> : null}
                {peers.map((peer) => (
                  <div className="lan-share-device" key={peer.deviceId}>
                    <span className={`lan-share-online-dot${peer.online ? " is-online" : ""}`} />
                    <div className="lan-share-device-name">
                      <strong>{peer.alias}</strong>
                      <span>{peer.paired ? "已配对" : peer.online ? "可配对" : "离线"}</span>
                    </div>
                    {peer.paired ? (
                      <button type="button" className="danger" onClick={() => void run(`forget-${peer.deviceId}`, async () => {
                        await lanShareApi.forget(peer.deviceId);
                        await loadShell();
                      })}>解除</button>
                    ) : (
                      <div className="lan-share-pair-actions">
                        <input
                          className="lan-share-code-input"
                          value={pairCodes[peer.deviceId] ?? ""}
                          placeholder="6 位配对码"
                          inputMode="numeric"
                          maxLength={6}
                          onChange={(event) => setPairCodes((current) => ({ ...current, [peer.deviceId]: event.target.value.replace(/\D/g, "") }))}
                        />
                        <button type="button" disabled={(pairCodes[peer.deviceId] ?? "").length !== 6} onClick={() => void run(`pair-${peer.deviceId}`, async () => {
                          await lanShareApi.pair({ deviceId: peer.deviceId, pairingCode: pairCodes[peer.deviceId] ?? "" });
                          await loadShell();
                        })}>配对</button>
                      </div>
                    )}
                  </div>
                ))}
              </section>
            </div>
          </aside>
        </div>
      ) : null}

      <div className={`lan-share-chat${status.enabled ? "" : " is-disabled"}`}>
        <aside className="lan-share-conversations">
          <div className="lan-share-conversations-title">
            <strong>消息</strong>
            <span>{conversations.length}</span>
          </div>
          {conversations.map((conversation) => (
            <button
              type="button"
              key={conversation.id}
              className={conversation.id === selectedId ? "is-active" : ""}
              onClick={() => selectConversation(conversation.id)}
            >
              <span className={`lan-share-online-dot${conversation.online ? " is-online" : ""}`} />
              <span className="lan-share-conversation-text">
                <strong>{conversation.title}</strong>
                <small>{conversation.lastMessage || (conversation.kind === "group" ? "发送给所有已配对设备" : "暂无消息")}</small>
              </span>
              {conversation.unreadCount > 0 ? <b>{conversation.unreadCount}</b> : null}
            </button>
          ))}
        </aside>

        <main className="lan-share-thread">
          <div className="lan-share-thread-title">
            <div>
              <strong>{selectedConversation?.title ?? (selectedId === "all" ? "所有设备" : "已解除配对的设备")}</strong>
              <span className={selectedConversation?.online ? "is-online" : ""}>
                <i />
                {selectedId === "all"
                  ? pairedCount > 0 ? `向 ${pairedCount} 台设备发送` : "暂无可用设备"
                  : !selectedConversation ? "请选择其他设备" : selectedConversation.online ? "在线" : "离线 · 上线后自动发送"}
              </span>
            </div>
            {selection ? (
              <button
                type="button"
                disabled={!!busy}
                title="全选当前列表 (Ctrl+A)"
                onClick={() => selection.size === messages.length ? setSelection(new Set()) : selectAll()}
              >{selection.size === messages.length ? "取消全选" : "全选"}</button>
            ) : messages.length > 0 ? (
              <button type="button" disabled={!!busy} onClick={() => {
                setShowAttachMenu(false);
                setSelection(new Set());
              }}>多选</button>
            ) : null}
          </div>
          <div ref={messagesScrollRef} className="lan-share-messages" onScroll={trackMessageScroll}>
            {messages.length === 0 ? (
              <div className="lan-share-empty-thread">
                <strong>开始传递</strong>
                <span>发送一条消息，或添加一个文件</span>
              </div>
            ) : null}
            {messages.map((message) => {
              const progress = messageProgress(message);
              const canRetry = message.direction === "outgoing" && ["failed", "partial", "canceled"].includes(message.status);
              const canCancel = message.direction === "outgoing" && ["queued", "sending"].includes(message.status);
              const checked = selection?.has(message.id) ?? false;
              return (
                <article
                  key={message.id}
                  className={`lan-share-message is-${message.direction}${selection ? " is-selecting" : ""}${checked ? " is-selected" : ""}`}
                  title={formatTime(message.createdAtUtc)}
                >
                  {selection ? (
                    <label className="lan-share-message-toggle">
                      <input
                        type="checkbox"
                        checked={checked}
                        disabled={!!busy}
                        aria-label={`选择记录 ${messagePreview(message).slice(0, 60)}`}
                        onChange={() => toggleMessage(message.id)}
                      />
                    </label>
                  ) : (
                    <button
                      type="button"
                      className="lan-share-delete-one"
                      disabled={!!busy}
                      title="删除这条记录"
                      aria-label="删除这条记录"
                      onClick={() => deleteMessages([message])}
                    >
                      <DesignIcon name="delete" />
                    </button>
                  )}
                  {message.direction === "incoming" && selectedConversation?.kind === "group" ? (
                    <div className="lan-share-message-meta">
                      <span>{message.senderAlias}</span>
                      <time>{formatTime(message.createdAtUtc)}</time>
                    </div>
                  ) : null}
                  <div className="lan-share-bubble">
                    {message.text ? <p>{message.text}</p> : null}
                    {message.attachments.map((attachment) => (
                      <LanAttachmentView
                        key={attachment.id}
                        attachment={attachment}
                        disabled={!!selection || !!busy}
                        onPreview={isImageAttachment(attachment)
                          ? () => setImagePreview(attachment)
                          : undefined}
                        onOpen={() => void run(`open-${attachment.id}`, async () => {
                          await lanShareApi.openAttachment(attachment.id);
                        })}
                        onReveal={() => void run(`reveal-${attachment.id}`, async () => {
                          await lanShareApi.revealAttachment(attachment.id);
                        })}
                      />
                    ))}
                    {progress !== null && message.status === "sending" ? (
                      <div className="lan-share-progress"><i style={{ width: `${progress}%` }} /><span>{progress}%</span></div>
                    ) : null}
                  </div>
                  {message.direction === "outgoing" ? (
                    <div className="lan-share-message-state">
                      <span aria-label={messageStatusLabel(message)}>{message.status === "delivered" ? "✓" : messageStatusLabel(message)}</span>
                      {message.deliveries.some((item) => item.lastError) ? (
                        <span className="lan-share-delivery-error" title={message.deliveries.map((item) => `${item.targetAlias}: ${item.lastError}`).join("\n")}>查看原因</span>
                      ) : null}
                      {canRetry && !selection ? <button type="button" disabled={!!busy} onClick={() => void run(`retry-${message.id}`, async () => {
                        await lanShareApi.retry(message.id);
                        await loadMessages(selectedId);
                      })}>重试</button> : null}
                      {canCancel && !selection ? <button type="button" disabled={!!busy} onClick={() => void run(`cancel-${message.id}`, async () => {
                        await lanShareApi.cancel(message.id);
                        await loadMessages(selectedId);
                      })}>取消</button> : null}
                    </div>
                  ) : null}
                </article>
              );
            })}
          </div>

          {selection ? (
            <div className="lan-share-composer lan-share-selection">
              <span aria-live="polite">已选 {selection.size} 条</span>
              <button type="button" disabled={!!busy} onClick={() => setSelection(null)}>取消</button>
              <button
                type="button"
                className="danger"
                title="删除已选记录 (Delete)"
                disabled={!!busy || selection.size === 0}
                onClick={() => deleteMessages(messages.filter((item) => selection.has(item.id)))}
              >{busy === "delete" ? "删除中…" : "删除"}</button>
            </div>
          ) : null}
          <div className="lan-share-composer" hidden={!!selection}>
            {files.length > 0 ? (
              <div className="lan-share-file-chips">
                {files.map((path) => (
                  <span key={path} className={isLocalImageFilePath(path) ? "is-image" : ""} title={path}>
                    {isLocalImageFilePath(path) ? (
                      <img src={clipApi.localImageUrl(path)} alt="" draggable={false} />
                    ) : <i aria-hidden="true">↗</i>}
                    <b>{fileName(path)}</b>
                    <button type="button" aria-label={`移除 ${fileName(path)}`} onClick={() => setFiles((current) => current.filter((item) => item !== path))}>×</button>
                  </span>
                ))}
              </div>
            ) : null}
            <div className="lan-share-composer-row">
              <div className="lan-share-attach" ref={attachMenuRef}>
                <button
                  type="button"
                  className="lan-share-attach-button"
                  aria-label="添加图片或文件"
                  title="添加图片或文件"
                  aria-expanded={showAttachMenu}
                  disabled={!status.enabled || busy !== ""}
                  onClick={() => setShowAttachMenu((current) => !current)}
                >＋</button>
                {showAttachMenu ? (
                  <div className="lan-share-attach-menu" role="menu">
                    <button type="button" role="menuitem" onClick={() => void run("pick-image", pickImage)}>
                      <i aria-hidden="true">▧</i><span><strong>图片</strong><small>直接显示预览</small></span>
                    </button>
                    <button type="button" role="menuitem" onClick={() => void run("pick-file", pickFiles)}>
                      <i aria-hidden="true">↗</i><span><strong>文件</strong><small>发送任意类型文件</small></span>
                    </button>
                  </div>
                ) : null}
              </div>
              <textarea
                rows={1}
                value={text}
                disabled={!status.enabled}
                title="Ctrl+Enter 发送"
                placeholder={status.enabled ? "输入消息…" : "开启局域网互传后即可发送"}
                onChange={(event) => setText(event.target.value)}
                onKeyDown={handleComposerKeyDown}
              />
              <button type="button" className="primary" disabled={!status.enabled || busy !== "" || (!text.trim() && files.length === 0)} onClick={() => void send()}>
                {busy === "send" ? "发送中…" : "发送"}
              </button>
            </div>
          </div>
        </main>
      </div>

      {imagePreview ? (
        <div
          className="lan-share-image-lightbox"
          role="dialog"
          aria-modal="true"
          aria-label={imagePreview.name}
          onMouseDown={() => setImagePreview(null)}
        >
          <div
            className="lan-share-image-lightbox-panel"
            onMouseDown={(event) => event.stopPropagation()}
          >
            <header className="lan-share-image-lightbox-header">
              <div>
                <strong title={imagePreview.name}>{imagePreview.name}</strong>
                <span>{formatBytes(imagePreview.sizeBytes)}</span>
              </div>
              <button
                type="button"
                className="lan-share-icon-button"
                aria-label="关闭预览"
                onClick={() => setImagePreview(null)}
              >
                ×
              </button>
            </header>
            <div className="lan-share-image-lightbox-stage">
              <img
                src={clipApi.localImageUrl(imagePreview.localPath)}
                alt={imagePreview.name}
                draggable={false}
              />
            </div>
            <footer className="lan-share-image-lightbox-footer">
              <button
                type="button"
                disabled={busy !== ""}
                onClick={() => void run(`open-${imagePreview.id}`, async () => {
                  await lanShareApi.openAttachment(imagePreview.id);
                })}
              >
                用系统打开
              </button>
              <button
                type="button"
                disabled={busy !== ""}
                onClick={() => void run(`reveal-${imagePreview.id}`, async () => {
                  await lanShareApi.revealAttachment(imagePreview.id);
                })}
              >
                定位
              </button>
              <button type="button" className="primary" onClick={() => setImagePreview(null)}>
                关闭
              </button>
            </footer>
          </div>
        </div>
      ) : null}
    </div>
  );
}
