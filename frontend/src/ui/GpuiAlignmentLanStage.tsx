import { useEffect, useLayoutEffect, useRef, useState, type ClipboardEvent, type DragEvent, type KeyboardEvent, type ReactNode } from "react";
import { NextIcon } from "./GpuiAlignmentNextStage";
import { GPUI_LAN_PAIRED_PEER_SAMPLES } from "./gpuiLanPeerSamples";
import { GpuiAlignmentDeviceSync } from "./GpuiAlignmentDeviceSync";
import clipboardFixture from "../../../ui-design/clip-main.fixture.json";
import designTokens from "../../../ui-design/clip-main.tokens.json";
import "./GpuiAlignmentLanStage.css";

export type LanScenario = "ready" | "unpaired" | "disabled" | "error";
export type LanDockClipItem = { id: string; text: string; kind: string; filePaths: string[]; thumbnail?: { asset: string; label: string } | null };
export const LAN_DESIGN_CLIP_MIME = "application/x-clip-design-item";
type LanLiveState = { scenario: LanScenario; sendHistoryItem?: (id: string) => void; sendCurrentHistoryItem?: (id: string) => void };
type DeviceKind = "desktop" | "laptop" | "phone";
type DeviceIconChoice = "auto" | DeviceKind;
type Peer = { id: string; name: string; kind: DeviceKind; iconOverride?: DeviceKind; online: boolean; paired: boolean };
type LocalDeviceProfile = { name: string; iconOverride?: DeviceKind };
type Attachment = { id: string; name: string; size: string; kind: "file" | "image"; previewUrl?: string };
type DraftClipItem = { id: string; text: string };
type Draft = { text: string; attachments: Attachment[]; clipItems: DraftClipItem[] };
type Delivery = "sent" | "queued" | "failed" | "sending" | "cancelled";
type Recipient = { id: string; name: string; delivery: Delivery };
type Message = {
  id: string;
  direction: "in" | "out";
  text: string;
  time: string;
  sentAt: number;
  attachments?: Attachment[];
  status: "received" | "delivered" | "sending" | "queued" | "failed" | "partial" | "cancelled";
  progress?: number;
  reason?: string;
  recipients?: Recipient[];
};
type Threads = Record<string, Message[]>;
type Panel = "connections" | "sessions" | "image" | null;
const sampleImageUrl = new URL("../../../ui-design/assets/clip-main-thumbnail.png", import.meta.url).href;
const sampleImageUrls = import.meta.glob<string>("../../../ui-design/assets/*.{png,jpg,jpeg,webp,gif,svg}", { eager: true, query: "?url", import: "default" });

const KNOWN_PEERS: Peer[] = GPUI_LAN_PAIRED_PEER_SAMPLES.map((peer) => ({ ...peer }));
const NEARBY_PEERS: Peer[] = [
  { id: "meeting", name: "会议室电脑", kind: "desktop", online: true, paired: false },
  { id: "mobile", name: "我的手机", kind: "phone", online: true, paired: false }
];
function detectedPeerIcon(peer: Peer): DeviceKind {
  if (peer.kind === "desktop" || peer.kind === "laptop" || peer.kind === "phone") return peer.kind;
  // Fast Refresh can preserve devices created before the kind field was added.
  return KNOWN_PEERS.find((sample) => sample.id === peer.id)?.kind
    ?? NEARBY_PEERS.find((sample) => sample.id === peer.id)?.kind
    ?? "desktop";
}
function peerIcon(peer: Peer): DeviceKind {
  return peer.iconOverride ?? detectedPeerIcon(peer);
}
const DEVICE_KIND_LABELS: Record<DeviceKind, string> = { desktop: "电脑", laptop: "笔记本", phone: "手机" };
function DeviceIconPicker({ id, name, choice, detected, onChange }: {
  id: string; name: string; choice: DeviceIconChoice; detected: DeviceKind; onChange: (value: DeviceIconChoice) => void;
}): JSX.Element {
  // Compact segmented control: "自动" stays a word, explicit kinds are icon-only with tooltips.
  return <fieldset className="lan-device-icon-picker" aria-label={`${name}的设备图标`}>
    <legend>{choice === "auto" ? `图标：自动（${DEVICE_KIND_LABELS[detected]}）` : `图标：${DEVICE_KIND_LABELS[choice]}`}</legend>
    <div className="lan-device-icon-options">{(["auto", "desktop", "laptop", "phone"] as const).map((value) => {
      const label = value === "auto" ? `自动识别（${DEVICE_KIND_LABELS[detected]}）` : `显示为${DEVICE_KIND_LABELS[value]}`;
      return <label className={`lan-device-icon-option${value === "auto" ? " is-auto" : ""}${choice === value ? " is-selected" : ""}`} key={value} title={label}>
        <input type="radio" name={`lan-device-icon-${id}`} value={value} checked={choice === value} aria-label={label} onChange={() => onChange(value)} />
        {value === "auto" ? <span>自动</span> : <NextIcon name={value} size={15} />}
      </label>;
    })}</div>
  </fieldset>;
}
// A fixed recent-copy sample, shared with the clipboard design stage.
const recentClipSample = clipboardFixture.items.find((item) => item.id === clipboardFixture.selectedId) ?? clipboardFixture.items[0];
const EMPTY_DRAFT: Draft = { text: "", attachments: [], clipItems: [] };
const RAPID_SEND_WINDOW_MS = 30_000;
const DELIVERY_LABELS: Record<Delivery, string> = {
  sent: "已送达", queued: "离线，等待上线", failed: "发送失败", sending: "发送中", cancelled: "已取消"
};

function initialThreads(): Threads {
  const sampleStart = Date.UTC(2026, 9, 17, 14, 20);
  const at = (minutes: number, seconds = 0) => sampleStart + minutes * 60_000 + seconds * 1000;
  return {
    work: [
      { id: "work-1", direction: "in", text: "把今天的讨论资料发到这台电脑就好。", time: "14:20", sentAt: at(0), status: "received" },
      { id: "work-2", direction: "out", text: "好的，这里是整理后的要点。\n1. 先确认窗口和设备状态\n2. 再发送资料", time: "14:21", sentAt: at(1), status: "delivered" },
      { id: "work-3", direction: "in", text: "收到，顺便看一下这张草图。", time: "14:22", sentAt: at(2), attachments: [{ id: "sketch", name: "界面草图.png", size: "268 KB", kind: "image" }], status: "received" },
      { id: "work-4", direction: "out", text: "", time: "14:24", sentAt: at(4), attachments: [{ id: "brief", name: "讨论纪要.pdf", size: "2.4 MB", kind: "file" }], status: "failed", reason: "连接中断，文件未送达。请确认对方互传仍在开启。" },
      { id: "work-5", direction: "out", text: "还有这份素材。", time: "14:24", sentAt: at(4, 8), attachments: [{ id: "assets", name: "设计素材.zip", size: "18.6 MB", kind: "file" }], status: "sending", progress: 43 }
    ],
    home: [
      { id: "home-1", direction: "out", text: "回家后在这台电脑继续整理。", time: "昨天 19:40", sentAt: at(-1120), status: "delivered" },
      { id: "home-2", direction: "out", text: "这条内容等你上线再收。", time: "14:18", sentAt: at(-2), status: "queued", reason: "设备离线，上线后自动发送。" }
    ],
    all: [
      { id: "all-1", direction: "out", text: "两台电脑都需要的项目资料。", time: "14:10", sentAt: at(-10), attachments: [{ id: "plan", name: "项目安排.pdf", size: "846 KB", kind: "file" }], status: "partial", recipients: [
        { id: "work", name: "工作笔记本", delivery: "sent" },
        { id: "home", name: "家用电脑", delivery: "failed" }
      ], reason: "家用电脑连接中断，尚未送达。" }
    ]
  };
}

function FocusPanel({ title, onClose, children }: { title: string; onClose: () => void; children: ReactNode }): JSX.Element {
  const ref = useRef<HTMLDivElement>(null);
  // Capture before the parent's layout effect makes the background inert.
  const previousFocus = useRef(document.activeElement instanceof HTMLElement ? document.activeElement : null);
  const closeRef = useRef(onClose);
  closeRef.current = onClose;
  useEffect(() => {
    const panel = ref.current;
    const focusable = () => Array.from(panel?.querySelectorAll<HTMLElement>(
      'button:not([disabled]), input:not([disabled]), textarea:not([disabled]), select:not([disabled]), summary, [tabindex="0"]'
    ) ?? []).filter((element) => element.checkVisibility());
    focusable()[0]?.focus();
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.isComposing || event.keyCode === 229) return;
      if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); closeRef.current(); }
      if (event.key !== "Tab") return;
      const controls = focusable();
      const first = controls[0];
      const last = controls[controls.length - 1];
      if (!first || !last) { event.preventDefault(); panel?.focus(); return; }
      if (event.shiftKey && (document.activeElement === first || !panel?.contains(document.activeElement))) {
        event.preventDefault(); last.focus();
      } else if (!event.shiftKey && (document.activeElement === last || !panel?.contains(document.activeElement))) {
        event.preventDefault(); first.focus();
      }
    };
    document.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("keydown", onKey, true);
      if (previousFocus.current?.isConnected && previousFocus.current.checkVisibility()) previousFocus.current.focus();
    };
  }, []);
  return <div className="lan-overlay" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose(); }}>
    <div className="lan-drawer" role="dialog" aria-modal="true" aria-label={title} ref={ref} tabIndex={-1}>
      <header className="lan-drawer-head"><strong>{title}</strong><button type="button" className="lan-icon-button" aria-label="关闭设备面板" onClick={onClose}><NextIcon name="close" /></button></header>
      <div className="lan-drawer-body">{children}</div>
    </div>
  </div>;
}

function FileItem({ attachment, available, transfer, state, details, onPreview, onAction }: {
  attachment: Attachment; available: boolean; onPreview: () => void; onAction: (action: string) => void;
  transfer?: ReactNode; state?: ReactNode; details?: ReactNode;
}): JSX.Element {
  return <div className={`lan-file-item${attachment.kind === "image" ? " is-image" : ""}`} role="group" aria-label={`${attachment.kind === "image" ? "图片" : "文件"}：${attachment.name}`}>
    {attachment.kind === "image" && <button type="button" className="lan-image-preview" aria-label={`预览${attachment.name}`} onClick={onPreview}><img src={attachment.previewUrl ?? sampleImageUrl} alt={attachment.previewUrl ? attachment.name : "固定样例：蓝色方形、黄色圆形与绿色横条"} draggable={false} /></button>}
    <div className="lan-file-item-main">
      {attachment.kind !== "image" && <span className="lan-file-item-icon"><NextIcon name="file" size={24} /></span>}
      <div className="lan-file-item-info"><strong title={attachment.name}>{attachment.name}</strong><div className="lan-file-item-meta"><span>{attachment.size}</span>{available && state}</div></div>
      {available && <div className="lan-file-item-actions"><button type="button" className="lan-text-button" aria-label={attachment.kind === "image" ? "查看图片" : "打开文件"} title={attachment.kind === "image" ? "查看图片" : "打开文件"} onClick={() => attachment.kind === "image" ? onPreview() : onAction("打开")}><NextIcon name="open-panel" size={14} /></button><button type="button" className="lan-text-button" aria-label="在文件夹中显示" title="在文件夹中显示" onClick={() => onAction("定位")}><NextIcon name="folder-open" size={14} /></button></div>}
    </div>
    {transfer && <div className="lan-file-item-transfer">{transfer}</div>}
    {!available && state && <div className="lan-file-item-footer"><div className="lan-file-item-state">{state}</div></div>}
    {details && <div className="lan-file-item-details">{details}</div>}
  </div>;
}

/** In-memory proposal. Recent copy uses fixtures; pasted files stay local. No host API or upload. */
export function GpuiAlignmentLanStage({ scenario, onScenario, docked = false, settingsOnly = false, accountOnline = false, settingsContent, visible = true, onClose, onOpenConnections, dragItems = [], onHistorySender }: {
  scenario: LanScenario; onScenario?: (value: LanScenario) => void; docked?: boolean; settingsOnly?: boolean; visible?: boolean; onClose?: () => void; dragItems?: LanDockClipItem[];
  accountOnline?: boolean;
  settingsContent?: (running: boolean) => ReactNode;
  onOpenConnections?: () => void;
  onHistorySender?: (sender?: (id: string) => void) => void;
}): JSX.Element {
  const [service, setService] = useState<"running" | "disabled" | "error">(scenario === "disabled" || scenario === "error" ? scenario : "running");
  const [peers, setPeers] = useState<Peer[]>(() => scenario === "unpaired" ? [] : KNOWN_PEERS.map((peer) => ({ ...peer })));
  const [active, setActive] = useState(scenario === "unpaired" ? "all" : "work");
  const [threads, setThreads] = useState<Threads>(() => settingsOnly || scenario === "unpaired" ? {} : initialThreads());
  const [drafts, setDrafts] = useState<Record<string, Draft>>({});
  const [panel, setPanel] = useState<Panel>(null);
  const panelEpoch = useRef(0);
  useLayoutEffect(() => { panelEpoch.current += 1; }, [panel]);
  const [previewImage, setPreviewImage] = useState<Attachment | null>(null);
  const [toast, setToast] = useState("");
  const [nearBottom, setNearBottom] = useState(true);
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const [deviceName, setDeviceName] = useState<string | LocalDeviceProfile>("办公台式机");
  const [nameDraft, setNameDraft] = useState("办公台式机");
  const [port, setPort] = useState("28766");
  const [portDraft, setPortDraft] = useState("28766");
  const [settingsError, setSettingsError] = useState("");
  const [advanced, setAdvanced] = useState(false);
  const [myCode, setMyCode] = useState("735 204");
  const [codeSeconds, setCodeSeconds] = useState(300);
  const codeGeneration = useRef(0);
  const [scanning, setScanning] = useState(false);
  const [scanDone, setScanDone] = useState(false);
  const [pairTarget, setPairTarget] = useState<Peer | null>(null);
  const [pairCode, setPairCode] = useState("");
  const [pairError, setPairError] = useState("");
  const [pairing, setPairing] = useState(false);
  const [removeConfirm, setRemoveConfirm] = useState<string | null>(null);
  const [retryingStart, setRetryingStart] = useState(false);
  const [draggingClip, setDraggingClip] = useState(false);
  const mainSurfaceRef = useRef<HTMLDivElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const composeRef = useRef<HTMLTextAreaElement>(null);
  const keepLatestVisible = useRef(nearBottom);
  keepLatestVisible.current = nearBottom;
  const composeActive = useRef(false);
  const selectionAfterPaste = useRef<{ conversation: string; caret: number } | null>(null);
  const objectUrls = useRef<Set<string>>(new Set());
  const sequence = useRef(0);
  const previousScenario = useRef<LanScenario | LanLiveState>(scenario);
  // Retain the existing ref and hook signature during an open preview's HMR.
  // A registered sender reads the latest render synchronously, including a
  // just-selected recipient before passive effects have run.
  const liveState: LanLiveState = typeof previousScenario.current === "string"
    ? { scenario: previousScenario.current } : previousScenario.current;
  previousScenario.current = liveState;
  const pendingTimers = useRef<Set<number>>(new Set());
  // Accept the original string state when updating an already-open preview.
  const localDevice = typeof deviceName === "string" ? { name: deviceName } : deviceName;
  const localDeviceIcon = localDevice.iconOverride ?? "desktop";
  const running = service === "running";
  const activePeer = peers.find((peer) => peer.id === active);
  const currentPaired = peers.filter((peer) => peer.paired);
  const canSend = running && (active === "all" ? currentPaired.length > 0 : !!activePeer?.paired);
  const draft = drafts[active] ?? EMPTY_DRAFT;
  const recentClipAdded = draft.clipItems.some((item) => item.id === recentClipSample.id);
  const messages = threads[active] ?? [];
  const selectedName = active === "all" ? "所有设备" : activePeer?.name ?? "已解除的设备";
  const pendingCount = messages.filter((message) => message.status === "queued" || message.status === "partial").length;
  useLayoutEffect(() => {
    const pending = selectionAfterPaste.current;
    if (!pending) return;
    selectionAfterPaste.current = null;
    if (pending.conversation === active) composeRef.current?.setSelectionRange(pending.caret, pending.caret);
  }, [active, draft.text]);

  // Keep the empty composer to one line, growing only for wrapped or explicit lines.
  // Re-measure the surface on resize so restored drafts also fit a narrower dock.
  useLayoutEffect(() => {
    const textarea = composeRef.current;
    if (!visible || !textarea) return;
    const resize = () => {
      const scrollTop = textarea.scrollTop;
      textarea.style.height = "0px";
      const height = Math.max(designTokens.lanDockProposal.composerLineHeight,
        Math.min(textarea.scrollHeight, designTokens.lanDockProposal.composerMaxHeight));
      textarea.style.height = `${height}px`;
      textarea.style.overflowY = textarea.scrollHeight > height + 1 ? "auto" : "hidden";
      textarea.scrollTop = scrollTop;
      if (keepLatestVisible.current && listRef.current) {
        listRef.current.scrollTop = listRef.current.scrollHeight;
      }
    };
    resize();
    const surface = textarea.closest(".lan-preview");
    const observer = new ResizeObserver(resize);
    if (surface) observer.observe(surface);
    return () => observer.disconnect();
  }, [active, draft.text, visible]);

  const later = (callback: () => void, milliseconds: number) => {
    const timer = window.setTimeout(() => { pendingTimers.current.delete(timer); callback(); }, milliseconds);
    pendingTimers.current.add(timer);
  };
  useEffect(() => () => { pendingTimers.current.forEach((timer) => window.clearTimeout(timer)); }, []);
  useEffect(() => () => { objectUrls.current.forEach((url) => URL.revokeObjectURL(url)); }, []);
  useLayoutEffect(() => { mainSurfaceRef.current?.toggleAttribute("inert", panel !== null); }, [panel]);
  useEffect(() => {
    setDraggingClip(false);
    onHistorySender?.(!settingsOnly && docked && visible ? liveState.sendCurrentHistoryItem : undefined);
    return () => onHistorySender?.(undefined);
  }, [panel, active, service, visible, docked, settingsOnly, peers, dragItems, onHistorySender]);
  useLayoutEffect(() => {
    if (!visible) { setPanel(null); composeActive.current = false; }
  }, [visible]);
  useEffect(() => {
    if (settingsOnly || !docked || !visible) return;
    const clearDrag = () => setDraggingClip(false);
    document.addEventListener("dragend", clearDrag);
    document.addEventListener("drop", clearDrag);
    window.addEventListener("blur", clearDrag);
    return () => {
      document.removeEventListener("dragend", clearDrag);
      document.removeEventListener("drop", clearDrag);
      window.removeEventListener("blur", clearDrag);
    };
  }, [docked, visible, settingsOnly]);
  useEffect(() => {
    if (settingsOnly || !docked || !visible || panel || !onClose) return;
    const closeOnEscape = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape" || event.isComposing || event.keyCode === 229 || composeActive.current) return;
      event.preventDefault(); event.stopPropagation(); setDraggingClip(false); onClose();
    };
    document.addEventListener("keydown", closeOnEscape);
    return () => document.removeEventListener("keydown", closeOnEscape);
  }, [docked, visible, panel, onClose, settingsOnly]);
  useEffect(() => {
    setService(scenario === "disabled" || scenario === "error" ? scenario : "running");
    if (scenario === "unpaired") {
      setPeers([]); setActive("all"); setScanDone(false); setPairTarget(null);
    } else if (liveState.scenario === "unpaired" && scenario === "ready") {
      setPeers((old) => old.length ? old : KNOWN_PEERS.map((peer) => ({ ...peer })));
      setActive("work");
    }
    liveState.scenario = scenario;
  }, [scenario]);
  useEffect(() => {
    if (!toast) return;
    const timer = window.setTimeout(() => setToast(""), 3800);
    return () => window.clearTimeout(timer);
  }, [toast]);
  const pairingVisible = visible && (settingsOnly || panel === "connections");
  useEffect(() => {
    if (!running || !pairingVisible) return;
    let expiresAt = 0;
    const renew = () => {
      const generation = ++codeGeneration.current;
      setMyCode(generation % 2 ? "906 138" : "735 204");
      expiresAt = Date.now() + 300_000;
      setCodeSeconds(300);
    };
    const update = () => {
      if (document.visibilityState !== "visible") return;
      const remaining = Math.ceil((expiresAt - Date.now()) / 1000);
      if (remaining <= 0) renew(); else setCodeSeconds(remaining);
    };
    // Opening pairing always presents a fresh code. Wall-clock expiry also
    // renews immediately after a background tab resumes, without timer drift.
    update();
    const timer = window.setInterval(update, 1000);
    document.addEventListener("visibilitychange", update);
    return () => {
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", update);
    };
  }, [running, pairingVisible]);
  useEffect(() => {
    if (settingsOnly || !running) return;
    const timer = window.setInterval(() => setThreads((old) => {
      let changed = false;
      const next: Threads = {};
      for (const [id, entries] of Object.entries(old)) {
        next[id] = entries.map((message) => {
          if (message.status !== "sending") return message;
          changed = true;
          const progress = Math.min(100, (message.progress ?? 0) + (message.attachments?.length ? 4 : 25));
          if (progress < 100) return { ...message, progress };
          const recipients = message.recipients?.map((recipient) => recipient.delivery === "sending" ? { ...recipient, delivery: "sent" as const } : recipient);
          const incomplete = recipients?.some((recipient) => recipient.delivery !== "sent");
          return { ...message, progress: 100, status: incomplete ? "partial" as const : "delivered" as const, recipients, reason: incomplete ? "离线设备上线后自动发送。" : undefined };
        });
      }
      return changed ? next : old;
    }), 600);
    return () => window.clearInterval(timer);
  }, [running, settingsOnly]);
  useLayoutEffect(() => {
    if (!visible) return;
    if (listRef.current) listRef.current.scrollTop = listRef.current.scrollHeight;
    setNearBottom(true);
  }, [active]);
  useLayoutEffect(() => {
    if (visible && nearBottom && listRef.current) listRef.current.scrollTop = listRef.current.scrollHeight;
  }, [messages, nearBottom, visible]);
  const changeService = (next: "running" | "disabled" | "error") => {
    setService(next);
    onScenario?.(next === "running" ? "ready" : next);
  };
  const selectSession = (id: string) => { setActive(id); setPanel(null); };
  const updateDraft = (change: Partial<Draft>) => setDrafts((old) => ({ ...old, [active]: { ...(old[active] ?? EMPTY_DRAFT), ...change } }));
  const appendMessage = (message: Message) => setThreads((old) => ({ ...old, [active]: [...(old[active] ?? []), message] }));
  const sendContent = (content: Draft, preserveDraft = false) => {
    if (!canSend || (!content.text.trim() && !content.attachments.length && !content.clipItems.length)) return;
    const recipients = active === "all" ? currentPaired.map((peer) => ({ id: peer.id, name: peer.name, delivery: peer.online ? "sending" as const : "queued" as const })) : undefined;
    const waiting = active !== "all" ? !activePeer?.online : recipients?.every((recipient) => recipient.delivery === "queued");
    appendMessage({
      id: `preview-${++sequence.current}`, direction: "out", text: [content.text, ...content.clipItems.map((item) => item.text)].filter((part) => part.trim()).join("\n\n"), time: "刚刚", sentAt: Date.now(), attachments: content.attachments.map((attachment) => ({ ...attachment })),
      status: waiting ? "queued" : "sending", progress: 0, recipients,
      reason: waiting ? "设备离线，上线后自动发送。" : undefined
    });
    if (!preserveDraft) updateDraft({ text: "", attachments: [], clipItems: [] });
    setNearBottom(true);
    if (!preserveDraft) composeRef.current?.focus();
  };
  const send = () => sendContent(draft);
  const dropBlockedReason = panel ? "请先关闭当前面板，再发送条目。" : !running ? service === "error" ? "互传启动成功后才能发送。" : "先开启互传，再发送条目。" : "先添加并配对设备，再发送条目。";
  const dragOver = (event: DragEvent<HTMLElement>) => {
    if (!docked) return;
    // Reject browser file navigation and text insertion as well as unsupported payloads.
    event.preventDefault();
    const inConversation = event.target instanceof Element && !!event.target.closest(".lan-conversation");
    const hasClip = Array.from(event.dataTransfer.types).includes(LAN_DESIGN_CLIP_MIME);
    setDraggingClip(!panel && inConversation && hasClip);
    event.dataTransfer.dropEffect = !panel && inConversation && hasClip && canSend ? "copy" : "none";
  };
  const dragLeave = (event: DragEvent<HTMLElement>) => {
    if (!docked) return;
    if (event.relatedTarget instanceof Node && event.currentTarget.contains(event.relatedTarget)) return;
    const bounds = event.currentTarget.getBoundingClientRect();
    // Child transitions can report a null relatedTarget; only clear after leaving the surface.
    if (event.clientX >= bounds.left && event.clientX < bounds.right && event.clientY >= bounds.top && event.clientY < bounds.bottom) return;
    setDraggingClip(false);
  };
  const sendClipItem = (id: string) => {
    if (!docked || !visible) return;
    const item = dragItems.find((candidate) => candidate.id === id);
    if (!item) { setToast("此设计预览仅接受左侧历史条目；图片和文件也可粘贴到输入框。"); return; }
    if (panel || !canSend) { setToast(dropBlockedReason); return; }
    const attachments: Attachment[] = item.kind === "ImageClipItem" ? [{
      id: `drop-image-${++sequence.current}`, name: item.thumbnail?.label || "剪贴板图片", size: "图片样例", kind: "image",
      previewUrl: sampleImageUrls[`../../../ui-design/assets/${item.thumbnail?.asset ?? ""}`] ?? sampleImageUrl
    }] : item.kind === "FileClipItem" ? item.filePaths.map((path) => ({
      id: `drop-file-${++sequence.current}`, name: path.split(/[\\/]/).filter(Boolean).pop() || "文件样例", size: "文件样例", kind: "file" as const
    })) : [];
    sendContent({ text: attachments.length ? "" : item.text, attachments, clipItems: [] }, true);
  };
  liveState.sendHistoryItem = sendClipItem;
  liveState.sendCurrentHistoryItem ??= (id: string) => liveState.sendHistoryItem?.(id);
  const dropClip = (event: DragEvent<HTMLElement>) => {
    if (!docked) return;
    event.preventDefault(); event.stopPropagation(); setDraggingClip(false);
    if (!(event.target instanceof Element) || !event.target.closest(".lan-conversation")) {
      setToast(`拖到${selectedName}的消息区即可发送。`); return;
    }
    sendClipItem(event.dataTransfer.getData(LAN_DESIGN_CLIP_MIME));
  };
  const updateMessage = (id: string, update: (message: Message) => Message) => setThreads((old) => ({
    ...old, [active]: (old[active] ?? []).map((message) => message.id === id ? update(message) : message)
  }));
  const retryMessage = (id: string) => {
    if (!running) { setToast("请先开启互传，再重试发送。"); return; }
    updateMessage(id, (message) => {
      const recipients = message.recipients?.map((recipient) => {
        if (recipient.delivery === "sent") return recipient;
        const peer = peers.find((item) => item.id === recipient.id && item.paired);
        return { ...recipient, delivery: peer?.online ? "sending" as const : "queued" as const };
      });
      const waiting = recipients ? !recipients.some((recipient) => recipient.delivery === "sending") : !activePeer?.online;
      return { ...message, recipients, status: waiting ? (recipients?.some((recipient) => recipient.delivery === "sent") ? "partial" : "queued") : "sending", progress: 0, reason: waiting ? "离线设备上线后自动发送。" : undefined };
    });
    setToast("已重试未送达内容；离线设备继续等待上线。");
  };
  const cancelMessage = (id: string) => {
    updateMessage(id, (message) => ({ ...message, status: "cancelled", reason: "已送达内容不会撤回。", recipients: message.recipients?.map((recipient) => recipient.delivery === "sent" ? recipient : { ...recipient, delivery: "cancelled" }) }));
    setToast("发送已取消。已送达内容不会撤回。");
  };
  const scan = () => {
    if (!running || scanning) return;
    setScanning(true);
    later(() => { setScanning(false); setScanDone(true); }, 1000);
  };
  const openConnections = (showAdvanced = false) => {
    if (onOpenConnections) { onOpenConnections(); return; }
    if (showAdvanced) setAdvanced(true);
    setPanel("connections");
    if (!scanDone && !showAdvanced) scan();
  };
  const pair = () => {
    if (!pairTarget) return;
    if (!/^\d{6}$/.test(pairCode)) { setPairError("请输入对方屏幕上的 6 位数字配对码。"); return; }
    if (pairCode !== "482916") { setPairError("配对码不正确或已过期，请核对对方屏幕后重试。"); return; }
    setPairError(""); setPairing(true);
    const acceptedPanelEpoch = panelEpoch.current;
    later(() => {
      setPeers((old) => [...old.filter((peer) => peer.id !== pairTarget.id), { ...pairTarget, paired: true }]);
      setPairing(false);
      if (panelEpoch.current === acceptedPanelEpoch) {
        setPairTarget(null); setPairCode(""); setActive(pairTarget.id); setPanel(null);
      }
      setToast(`已与${pairTarget.name}配对，现在可以发送内容。`);
    }, 700);
  };
  const saveSettings = () => {
    if (!nameDraft.trim() || nameDraft.trim().length > 32) { setSettingsError("设备名称须为 1–32 个字符。"); return; }
    const parsed = Number(portDraft);
    if (!/^\d+$/.test(portDraft) || !Number.isInteger(parsed) || parsed < 1024 || parsed > 65535) { setSettingsError("端口请输入 1024–65535 之间的整数。"); return; }
    if (portDraft === "28965") { setSettingsError("28965 已用于本机服务，请选择其他端口。"); return; }
    setDeviceName({ ...localDevice, name: nameDraft.trim() }); setPort(String(parsed)); setSettingsError(""); setToast("连接设置已保存（仅本次预览）。");
  };
  const retryStart = () => {
    if (retryingStart) return;
    setRetryingStart(true);
    later(() => { setRetryingStart(false); changeService("running"); setToast("互传已开启（样例演示）。"); }, 900);
  };
  const addFiles = (files: File[]) => {
    if (!files.length) return;
    const attachments: Attachment[] = files.map((file) => {
      const kind = file.type.startsWith("image/") || /\.(png|jpe?g|gif|webp|bmp|avif|svg)$/i.test(file.name) ? "image" : "file";
      const previewUrl = kind === "image" ? URL.createObjectURL(file) : undefined;
      if (previewUrl) objectUrls.current.add(previewUrl);
      const units = ["B", "KB", "MB", "GB"];
      const unit = file.size ? Math.min(Math.floor(Math.log(file.size) / Math.log(1024)), units.length - 1) : 0;
      return { id: `attachment-${++sequence.current}`, name: file.name || "粘贴的图片", size: `${Number((file.size / 1024 ** unit).toFixed(1))} ${units[unit]}`, kind, previewUrl };
    });
    setDrafts((old) => {
      const current = old[active] ?? EMPTY_DRAFT;
      return { ...old, [active]: { ...current, attachments: [...current.attachments, ...attachments] } };
    });
    composeRef.current?.focus();
  };
  const addRecentClipItem = () => {
    if (recentClipAdded) return;
    setDrafts((old) => {
      const current = old[active] ?? EMPTY_DRAFT;
      if (current.clipItems.some((item) => item.id === recentClipSample.id)) return old;
      return { ...old, [active]: { ...current, clipItems: [...current.clipItems, { id: recentClipSample.id, text: recentClipSample.text }] } };
    });
    composeRef.current?.focus();
  };
  const pasteIntoComposer = (event: ClipboardEvent<HTMLTextAreaElement>) => {
    const files = Array.from(event.clipboardData.files);
    if (!files.length) return;
    event.preventDefault();
    addFiles(files);
    const pastedText = event.clipboardData.getData("text/plain");
    if (pastedText) {
      const start = event.currentTarget.selectionStart;
      const end = event.currentTarget.selectionEnd;
      selectionAfterPaste.current = { conversation: active, caret: start + pastedText.length };
      updateDraft({ text: draft.text.slice(0, start) + pastedText + draft.text.slice(end) });
    }
  };
  const removeAttachment = (id: string) => {
    const attachment = draft.attachments.find((item) => item.id === id);
    updateDraft({ attachments: draft.attachments.filter((item) => item.id !== id) });
    const url = attachment?.previewUrl;
    if (url && !Object.values(threads).some((entries) => entries.some((message) => message.attachments?.some((item) => item.previewUrl === url)))) {
      URL.revokeObjectURL(url); objectUrls.current.delete(url);
    }
  };
  const composerKey = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key !== "Enter" || event.shiftKey || event.altKey || event.metaKey) return;
    if (composeActive.current || event.nativeEvent.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    if (!event.repeat) send();
  };
  const copyText = (element: HTMLElement | null) => {
    if (!element) return;
    const range = document.createRange(); range.selectNodeContents(element);
    const selection = window.getSelection(); selection?.removeAllRanges(); selection?.addRange(range);
    setToast("正文已选中，可按 Ctrl+C 复制。");
  };

  const codeLive = running && codeSeconds > 0;
  const discoveryStatus = service === "error" ? `启动失败 · 端口 ${port} 被占用`
    : !running ? "已关闭 · 互传和剪贴板同步暂停"
    : accountOnline ? "已开启 · 同账号设备和附近设备可发现本机" : "已开启 · 附近设备可发现本机";
  const toggleService = () => service === "error" ? retryStart() : changeService(running ? "disabled" : "running");
  const pairCandidates = [
    ...NEARBY_PEERS.filter((target) => !peers.some((peer) => peer.id === target.id)).map((peer) => ({ peer, note: "可配对", available: true })),
    ...peers.filter((peer) => !peer.paired).map((peer) => ({ peer, note: peer.online ? "可重新配对" : "离线，等待设备上线", available: peer.online }))
  ];
  const pairForm = (target: Peer) => <form className="lan-pair-form" onSubmit={(event) => { event.preventDefault(); pair(); }}>
    <label htmlFor="lan-pair-code">输入{target.name}屏幕上的 6 位配对码</label>
    <div><input id="lan-pair-code" aria-describedby="lan-pair-help" aria-invalid={!!pairError} inputMode="numeric" autoComplete="off" maxLength={6} value={pairCode} onChange={(event) => { setPairCode(event.target.value.replace(/\D/g, "").slice(0, 6)); setPairError(""); }} placeholder="000000" autoFocus disabled={pairing} /><button type="submit" className="lan-button lan-button-primary" disabled={!/^\d{6}$/.test(pairCode) || pairing}>{pairing ? "正在配对…" : "配对"}</button><button type="button" className="lan-text-button" disabled={pairing} onClick={() => { setPairTarget(null); setPairCode(""); }}>取消</button></div>
    {pairError ? <p className="lan-inline-error" role="alert">{pairError}</p> : <p id="lan-pair-help">预览可输入 482916，测试成功配对。</p>}
  </form>;
  const connectionsPanel = <div className="lan-connections">
    {(docked || settingsOnly) && <div className={`lan-service-card${running ? " is-on" : ""}${service === "error" ? " is-error" : ""}`}>
      <span className="lan-row-text"><b>设备发现与互传</b><small>{discoveryStatus}</small></span>
      <button type="button" className={`lan-switch${running ? " is-on" : ""}`} role="switch" aria-checked={running} aria-label={running ? "关闭设备发现与互传" : "开启设备发现与互传"} onClick={toggleService} title={running ? "关闭设备发现与互传" : "开启设备发现与互传"}><span /></button>
    </div>}
    {settingsOnly && settingsContent?.(running)}

    <section className="lan-connection-section" aria-labelledby="lan-section-local">
      <div className="lan-section-heading"><h3 id="lan-section-local">此设备</h3></div>
      <div className="lan-card">
        <div className="lan-row lan-local-device-row">
          <span className="lan-tile"><NextIcon name={localDeviceIcon} size={18} /></span>
          <span className="lan-row-text"><b>{localDevice.name}</b><small>其他设备将看到此名称</small></span>
          <DeviceIconPicker id="local" name={localDevice.name} choice={localDevice.iconOverride ?? "auto"} detected="desktop" onChange={(value) => setDeviceName({ ...localDevice, iconOverride: value === "auto" ? undefined : value })} />
        </div>
        <div className={`lan-code-block${codeLive ? "" : " is-idle"}`}>
          <div className="lan-code-label"><span>配对码</span><span className="lan-code-timer">{!running ? "开启互传后显示" : codeSeconds ? `${Math.floor(codeSeconds / 60)}:${String(codeSeconds % 60).padStart(2, "0")} 后自动更新` : "正在更新…"}</span></div>
          <div className="lan-code-row">
            <div className="lan-code-digits" role="img" aria-label={codeLive ? `本机配对码 ${myCode}` : "暂无可用配对码"}>
              {myCode.replace(/\D/g, "").split("").map((digit, index) => <span key={index}>{codeLive ? digit : ""}</span>)}
            </div>
          </div>
          {codeLive && <div className="lan-code-meter" aria-hidden><span style={{ width: `${(codeSeconds / 300) * 100}%` }} /></div>}
          <p className="lan-card-note">{running ? `在另一台设备上选择「${localDevice.name}」，然后输入此码。` : "开启互传后，其他设备才能找到并添加此设备。"}</p>
        </div>
      </div>
    </section>

    <section className="lan-connection-section" aria-labelledby="lan-section-nearby">
      <div className="lan-section-heading">
        <h3 id="lan-section-nearby">添加附近设备</h3>
        {running && <button type="button" className="lan-text-button" disabled={scanning} onClick={scan}><span className={scanning ? "lan-spin" : undefined}><NextIcon name="refresh" size={13} /></span>{scanning ? "正在查找…" : "重新查找"}</button>}
      </div>
      <p className="lan-section-note">选择对方，再输入对方屏幕上的 6 位配对码。</p>
      <div className="lan-card">
        {!running ? <div className="lan-card-empty"><p>先开启互传，再查找附近设备。</p><button type="button" className="lan-button lan-button-primary" disabled={retryingStart} onClick={toggleService}>{service === "error" ? retryingStart ? "正在启动…" : "重试启动" : "开启互传"}</button></div>
          : scanning && !scanDone ? <div className="lan-card-empty" role="status"><span className="lan-spin"><NextIcon name="refresh" size={18} /></span><p>正在查找同一局域网中的设备…</p></div>
          : !scanDone ? <div className="lan-card-empty"><p>还没有找到附近设备。</p><button type="button" className="lan-button" onClick={scan}>查找设备</button></div>
          : <>
            {pairCandidates.map(({ peer, note, available }) => <div className={`lan-row-group${pairTarget?.id === peer.id ? " is-pairing" : ""}`} key={peer.id}>
              <div className="lan-row">
                <span className="lan-tile"><NextIcon name={peerIcon(peer)} size={18} /></span>
                <span className="lan-row-text"><b>{peer.name}</b><small>{note}</small></span>
                {pairTarget?.id !== peer.id && <button type="button" className="lan-button" disabled={!available || pairing} onClick={() => { setPairTarget(peer); setPairCode(""); setPairError(""); }}>配对</button>}
              </div>
              {pairTarget?.id === peer.id && pairForm(peer)}
            </div>)}
            <div className="lan-row is-unavailable">
              <span className="lan-tile"><NextIcon name="desktop" size={18} /></span>
              <span className="lan-row-text"><b>演示电脑</b><small>对方尚未开启配对</small></span>
            </div>
          </>}
      </div>
      <p className="lan-help-text">找不到设备？确认两台设备在同一局域网、对方已开启互传，并允许 ClipHost 通过防火墙。</p>
    </section>

    <section className="lan-connection-section" aria-labelledby="lan-section-paired">
      <div className="lan-section-heading"><h3 id="lan-section-paired">已配对设备{currentPaired.length > 0 && <small>{currentPaired.length}</small>}</h3></div>
      <div className="lan-card">
        {currentPaired.length === 0 ? <div className="lan-card-empty"><p>尚未配对设备，先从附近设备中添加。</p></div> : currentPaired.map((peer) => <div className="lan-row-group" key={peer.id}>
          <div className="lan-row lan-paired-row">
            <span className="lan-tile"><NextIcon name={peerIcon(peer)} size={18} /><i className={peer.online && running ? "is-online" : ""} /></span>
            <span className="lan-row-text"><b>{peer.name}</b><small>{peer.online ? "在线" : "离线"}</small></span>
            <DeviceIconPicker id={peer.id} name={peer.name} choice={peer.iconOverride ?? "auto"} detected={detectedPeerIcon(peer)} onChange={(value) => setPeers((old) => old.map((item) => item.id === peer.id ? { ...item, iconOverride: value === "auto" ? undefined : value } : item))} />
            <button type="button" className="lan-text-button lan-unpair" aria-expanded={removeConfirm === peer.id} onClick={() => setRemoveConfirm(removeConfirm === peer.id ? null : peer.id)}>解除配对</button>
          </div>
          {removeConfirm === peer.id && <div className="lan-remove-confirm"><p>解除与{peer.name}的配对？历史消息会保留，之后发送需重新配对。</p><div><button type="button" className="lan-text-button" onClick={() => setRemoveConfirm(null)}>取消</button><button type="button" className="lan-button lan-button-danger" onClick={() => { setPeers((old) => old.map((item) => item.id === peer.id ? { ...item, paired: false } : item)); setRemoveConfirm(null); setToast("已解除配对，历史消息已保留。"); }}>确认解除</button></div></div>}
        </div>)}
      </div>
    </section>

    {!settingsOnly && <GpuiAlignmentDeviceSync peers={currentPaired} />}

    <details className="lan-advanced lan-card" open={advanced} onToggle={(event) => setAdvanced(event.currentTarget.open)}>
      <summary><NextIcon name="gear" size={15} /><span>高级连接设置</span><NextIcon name="chevron-right" size={13} /></summary>
      <div>
        <label>本机设备名称<input value={nameDraft} maxLength={40} onChange={(event) => setNameDraft(event.target.value)} /></label>
        <label>监听端口<input value={portDraft} inputMode="numeric" onChange={(event) => setPortDraft(event.target.value)} /></label>
        {settingsError ? <p className="lan-inline-error" role="alert">{settingsError}</p> : <p className="lan-help-text">其他设备会看到此名称。修改仅在本次预览中生效。</p>}
        <button type="button" className="lan-button" onClick={saveSettings}>保存</button>
      </div>
    </details>
    <p className="lan-preview-footnote">设计预览 · 使用虚构设备和内容，刷新页面后重置。</p>
  </div>;

  if (settingsOnly) return <section className="lan-preview lan-settings-preview" aria-label="跨设备设置设计预览">
    <header className="lan-settings-heading"><h2>跨设备</h2>
      <p role="status">{toast || "登录同一 Alinko 账号可跨网发现设备。互传和同步需要直连。"}</p>
    </header>
    {connectionsPanel}
  </section>;

  const sessions = <>
    <div className="lan-session-tools"><span>设备</span><button type="button" className="lan-text-button" onClick={() => openConnections()}><NextIcon name="plus" size={14} />添加设备</button></div>
    <nav className="lan-session-list" aria-label="互传会话">
      <button type="button" className={`lan-session${active === "all" ? " is-active" : ""}`} onClick={() => selectSession("all")} aria-current={active === "all" ? "page" : undefined}>
        <span className="lan-device-icon"><NextIcon name="all" size={19} /></span><span><b>所有设备</b><small>{currentPaired.length ? `${currentPaired.length} 台已配对设备` : "尚未添加设备"}</small></span>
      </button>
      {peers.map((peer) => <button key={peer.id} type="button" className={`lan-session${active === peer.id ? " is-active" : ""}`} onClick={() => selectSession(peer.id)} aria-current={active === peer.id ? "page" : undefined}>
        <span className="lan-device-icon"><NextIcon name={peerIcon(peer)} size={20} /><i className={peer.online ? "is-online" : ""} /></span><span><b>{peer.name}</b><small>{peer.online ? "在线" : "离线"}{!peer.paired ? " · 已解除配对" : ""}</small></span>
      </button>)}
    </nav>
    {!currentPaired.length && <p className="lan-sidebar-hint">登录同一账号或用配对码添加附近设备。</p>}
    <div className="lan-this-device"><NextIcon name={localDeviceIcon} /><span><b>{localDevice.name}</b><small>此设备</small></span></div>
  </>;

  return <section className={`gpui-align-stage lan-preview${docked ? " is-docked" : ""}`} data-gpui-alignment-stage="lan" aria-label={docked ? "右侧设备互传设计预览" : "设备互传设计预览"} onDragEnter={dragOver} onDragOver={dragOver} onDragLeave={dragLeave} onDrop={dropClip}>
    <div className="lan-main-surface" ref={mainSurfaceRef}>
      <header className="lan-caption">
        <strong>设备互传</strong>
        {!docked && <span className={`lan-service-state${service === "error" ? " is-error" : ""}`}><i className={running ? "is-online" : ""} />{running ? "互传已开启" : service === "error" ? "启动失败" : "互传已关闭"}</span>}
        <span className="lan-caption-space" />
        <button type="button" className={`${docked ? "lan-icon-button" : "lan-text-button"} lan-connections-trigger`} aria-label="设备与连接" title="设备与连接" onClick={() => openConnections()}><NextIcon name="sliders" />{!docked && "设备与连接"}</button>
        {!docked && <button type="button" className={`lan-switch${running ? " is-on" : ""}`} role="switch" aria-checked={running} aria-label={running ? "关闭设备发现与互传" : "开启设备发现与互传"} onClick={() => service === "error" ? retryStart() : changeService(running ? "disabled" : "running")} title={running ? "关闭设备发现与互传" : "开启设备发现与互传"}><span /></button>}
        {docked && <button type="button" className="lan-icon-button lan-dock-close" aria-label="关闭设备互传面板" title="关闭设备互传面板 · Esc" onClick={onClose}><NextIcon name="close" /></button>}
      </header>
      <div className="lan-workspace">
        {!docked && <aside className="lan-sidebar">{sessions}</aside>}
        <main className="lan-conversation">
          <header className="lan-target">
            {docked ? <button type="button" className="lan-target-picker" aria-label={`当前会话：${selectedName}，点击切换设备`} aria-haspopup="dialog" onClick={() => setPanel("sessions")}>
              <span className="lan-device-icon"><NextIcon name={active === "all" ? "all" : activePeer ? peerIcon(activePeer) : "desktop"} size={20} />{active !== "all" && <i className={activePeer?.online && running ? "is-online" : ""} />}</span>
              <span><b>{selectedName}</b><small>{!running ? "互传未开启" : active === "all" ? `${currentPaired.filter((peer) => peer.online).length}/${currentPaired.length} 台在线 · 离线设备排队` : !activePeer?.paired ? "已解除配对 · 历史消息保留" : activePeer.online ? "在线 · 可直接发送" : "离线 · 发送后排队"}</small></span>
              <NextIcon name="chevron-right" size={14} />
            </button> : <>
              <button type="button" className="lan-mobile-session" aria-label="切换设备会话" onClick={() => setPanel("sessions")}><NextIcon name="layout-sidebar" /></button>
              <div><h2>{selectedName}</h2><p>{active === "all" ? currentPaired.length ? `发送到 ${currentPaired.length} 台已配对设备；离线设备自动排队` : "配对后，可以在这里向所有设备发送" : !activePeer?.paired ? "已解除配对，历史消息保留" : activePeer.online ? "在线 · 可接收内容" : "离线 · 发送后排队，上线自动继续"}</p></div>
              {active === "all" && currentPaired.length > 0 && <span className="lan-target-count">{running ? `${currentPaired.filter((peer) => peer.online).length}/${currentPaired.length} 在线` : `${currentPaired.length} 台已配对`}</span>}
            </>}
          </header>
          {service !== "running" && <div className={`lan-service-banner${service === "error" ? " is-error" : ""}`} role="status">
            <div><b>{service === "error" ? "互传未能启动" : "互传已关闭"}</b><p>{service === "error" ? `端口 ${port} 已被其他程序占用。检查连接设置后重试。` : "先开启互传，再发送或接收内容。当前草稿已保留。"}</p></div>
            {service === "error" ? <div className="lan-banner-actions"><button type="button" className="lan-button" disabled={retryingStart} onClick={retryStart}>{retryingStart ? "正在启动…" : "重试启动"}</button><button type="button" className="lan-text-button" onClick={() => openConnections(true)}>连接设置</button></div> : <button type="button" className="lan-button" onClick={() => changeService("running")}>开启互传</button>}
          </div>}
          <div className="lan-message-wrap">
            <div className="lan-messages" ref={listRef} role="log" aria-label={`${selectedName}的消息记录`} onScroll={() => {
              const list = listRef.current; if (list) setNearBottom(list.scrollHeight - list.scrollTop - list.clientHeight < 42);
            }}>
              {currentPaired.length === 0 && peers.length === 0 ? <div className="lan-first-use"><span className="lan-empty-icon"><NextIcon name="desktop" size={30} /></span><h3>把内容发到另一台电脑</h3><p>在两台电脑上开启互传并登录同一 Alinko 账号，即可自动查找设备。</p><button type="button" className="lan-button" onClick={() => openConnections()}><NextIcon name="plus" />添加设备</button><small>同一局域网内也可用配对码连接，无需登录。</small></div> : <>
                <div className="lan-day-label">今天 · 固定样例</div>
                {!messages.length && <div className="lan-empty-history"><h3>已准备好互传</h3><p>输入文字，或添加图片和文件开始发送。</p></div>}
                {messages.map((message, index) => {
                  const attachments = message.attachments ?? [];
                  const singleFile = attachments.length === 1;
                  const previous = messages[index - 1];
                  const elapsed = previous ? message.sentAt - previous.sentAt : Infinity;
                  const continuesPrevious = previous?.direction === message.direction && (message.direction === "out" || active !== "all") && elapsed >= 0 && elapsed <= RAPID_SEND_WINDOW_MS;
                  const author = message.direction === "in" ? selectedName : "我";
                  const succeeded = message.status === "received" || message.status === "delivered";
                  const transfer = message.status === "sending" ? <div className="lan-transfer"><div><span>{running ? "发送中" : "已暂停，开启后继续"} · {message.progress ?? 0}%</span><button type="button" className="lan-text-button" onClick={() => cancelMessage(message.id)}>取消</button></div><progress max="100" value={message.progress ?? 0} aria-label={attachments.length ? "文件发送进度" : "消息发送进度"} /></div> : undefined;
                  const state = message.status !== "sending" || message.recipients ? <div className={`lan-message-status${succeeded ? " is-success" : ""}${message.status === "failed" ? " is-error" : ""}`}>
                    {succeeded && <span className="lan-delivery-mark" role="img" aria-label={message.status === "received" ? "已接收" : "已送达"} title={message.status === "received" ? "已接收" : "已送达"}>✓</span>}
                    {message.status === "failed" && <><span title={message.reason}>发送失败</span><button type="button" className="lan-text-button" onClick={() => retryMessage(message.id)}>重试</button></>}
                    {message.status === "queued" && <><span title={running ? "等待设备上线，自动发送" : "已排队，开启互传后继续"}>{running ? "等待上线" : "已排队"}</span><button type="button" className="lan-text-button" onClick={() => cancelMessage(message.id)}>取消排队</button></>}
                    {message.status === "cancelled" && <><span title="已送达内容不会撤回">已取消</span><button type="button" className="lan-text-button" onClick={() => retryMessage(message.id)}>重新发送</button></>}
                    {message.recipients && <button type="button" className="lan-text-button lan-recipient-toggle" aria-expanded={!!expanded[message.id]} onClick={() => setExpanded((old) => ({ ...old, [message.id]: !old[message.id] }))}>{message.recipients.filter((recipient) => recipient.delivery === "sent").length}/{message.recipients.length} 台已送达<NextIcon name="chevron-right" size={12} /></button>}
                    {message.status === "partial" && <><span title={message.reason}>部分未送达</span><button type="button" className="lan-text-button" aria-label="仅重试未送达" onClick={() => retryMessage(message.id)}>重试</button><button type="button" className="lan-text-button" aria-label="取消剩余发送" onClick={() => cancelMessage(message.id)}>取消</button></>}
                  </div> : undefined;
                  const details = message.recipients && expanded[message.id] ? <div className="lan-recipient-details">{message.recipients.map((recipient) => <div key={recipient.id}><span>{recipient.name}</span><span>{DELIVERY_LABELS[recipient.delivery]}</span></div>)}</div> : undefined;
                  return <article key={message.id} className={`lan-message is-${message.direction}${attachments.length ? " has-attachments" : ""}${continuesPrevious ? " is-continuation" : ""}`} title={`${author} · ${message.time}`} aria-label={`${author} · ${message.time}`}>
                    {!continuesPrevious && message.direction === "in" && <div className="lan-message-meta"><span>{author}</span><time>{message.time}</time></div>}
                    {message.text && <div className={`lan-bubble lan-text-bubble${!attachments.length && succeeded && !message.recipients ? " has-success" : ""}`}>
                      <div className="lan-message-text">{message.text}</div>
                      {!attachments.length && succeeded && !message.recipients && <div className="lan-bubble-state">{state}</div>}
                      <button type="button" className="lan-copy-message" aria-label="选择正文以复制" title="预览：选中正文，然后按 Ctrl+C 复制" onClick={(event) => copyText(event.currentTarget.parentElement?.querySelector<HTMLElement>(".lan-message-text") ?? null)}><NextIcon name="copy" size={13} /></button>
                    </div>}
                    {attachments.length > 0 && <div className="lan-message-items">{attachments.map((attachment) => <FileItem key={attachment.id} attachment={attachment} available={message.status === "received" || message.status === "delivered"} transfer={singleFile ? transfer : undefined} state={singleFile ? state : undefined} details={singleFile ? details : undefined} onPreview={() => { setPreviewImage(attachment); setPanel("image"); }} onAction={(action) => setToast(`预览：${action}「${attachment.name}」。此处仅展示样例反馈。`)} />)}</div>}
                    {!singleFile && !(succeeded && !attachments.length && !message.recipients) && <div className={attachments.length > 1 ? "lan-batch-state" : "lan-text-state"}>
                      {attachments.length > 1 && <small className="lan-batch-label">本次发送 · {attachments.length} 个附件</small>}
                      {transfer}{state}{details}
                    </div>}
                  </article>;
                })}
              </>}
            </div>
            {!nearBottom && <button type="button" className="lan-jump-latest" onClick={() => { setNearBottom(true); if (listRef.current) listRef.current.scrollTop = listRef.current.scrollHeight; }}>回到最新消息</button>}
          </div>
          <footer className="lan-composer">
            <div className="lan-compose-box">
              {(draft.clipItems.length > 0 || draft.attachments.length > 0) && <div className="lan-attachment-chips">{draft.clipItems.map((item) => <span key={item.id} className="lan-clipboard-chip" title={item.text}><span className="lan-clipboard-chip-icon"><NextIcon name="clipboard" size={18} /></span><span><small>最近复制 · 文本</small><b>{item.text}</b></span><button type="button" className="lan-icon-button" aria-label="移除最近复制的条目" onClick={() => updateDraft({ clipItems: draft.clipItems.filter((clip) => clip.id !== item.id) })}><NextIcon name="close" size={12} /></button></span>)}{draft.attachments.map((attachment) => <span key={attachment.id}>{attachment.previewUrl ? <img src={attachment.previewUrl} alt="" /> : <NextIcon name={attachment.kind} size={16} />}<span><b>{attachment.name}</b><small>{attachment.size}</small></span><button type="button" className="lan-icon-button" aria-label={`移除${attachment.name}`} onClick={() => removeAttachment(attachment.id)}><NextIcon name="close" size={12} /></button></span>)}</div>}
              <div className="lan-compose-entry">
                <button type="button" className={`lan-add-file${recentClipAdded ? " is-added" : ""}`} aria-label="添加最近复制的一条" title={recentClipAdded ? "最近复制的条目已添加" : "添加最近复制的一条"} disabled={recentClipAdded} onClick={addRecentClipItem}><NextIcon name="plus" size={18} /></button>
                <textarea ref={composeRef} aria-label={`发送给${selectedName}的内容`} value={draft.text} onChange={(event) => updateDraft({ text: event.target.value })} onCompositionStart={() => { composeActive.current = true; }} onCompositionEnd={() => { composeActive.current = false; }} onKeyDown={composerKey} onPaste={pasteIntoComposer} rows={1} placeholder="输入消息…" />
                <button type="button" className="lan-send" aria-label={activePeer && !activePeer.online ? "加入队列" : "发送"} title={activePeer && !activePeer.online ? "加入离线队列 · Enter 发送 / Shift+Enter 换行" : "Enter 发送 / Shift+Enter 换行"} disabled={!canSend || (!draft.text.trim() && !draft.attachments.length && !draft.clipItems.length)} onClick={send}><NextIcon name="arrow-up" size={16} /></button>
              </div>
            </div>
            {(!running || !canSend || pendingCount > 0) && <div className="lan-compose-status" role="status">{!running ? service === "error" ? "启动成功后才能发送；草稿已保留。" : "互传已关闭；草稿已保留。" : !canSend ? "添加并配对设备后即可发送。" : `${pendingCount} 条内容等待送达`}</div>}
          </footer>
          {docked && draggingClip && <div className={`lan-drop-overlay${!canSend ? " is-blocked" : ""}`} role="status">
            <div><NextIcon name={canSend ? "arrow-up" : "desktop"} size={24} /><strong>{canSend ? `松开发送给${selectedName}` : dropBlockedReason}</strong><span>{canSend ? active === "all" ? `发给 ${currentPaired.length} 台已配对设备；离线设备自动排队` : activePeer?.online ? "仅发送拖入的这一条，输入草稿会保留" : "设备离线，加入队列后上线自动发送" : "输入草稿会保留"}</span></div>
          </div>}
        </main>
      </div>
    </div>
    {panel && visible && <FocusPanel title={panel === "sessions" ? "选择设备" : panel === "image" ? "图片预览" : "设备与连接"} onClose={() => { setPanel(null); setRemoveConfirm(null); setPairTarget(null); setPairCode(""); }}>
      {panel === "sessions" ? <div className="lan-mobile-sessions">{sessions}</div> : panel === "image" ? <div className="lan-image-lightbox"><img src={previewImage?.previewUrl ?? sampleImageUrl} alt={previewImage?.name ?? "图片预览"} /><p>{previewImage?.name ?? "界面草图.png"}</p></div> : connectionsPanel}
    </FocusPanel>}
    {toast && <div className="lan-toast" role="status">{toast}</div>}
  </section>;
}
