import { callHost } from "../bridge/hostClient";
import { HostBridgeMethods } from "../bridge/methods";

export type LanPairingCode = {
  code: string;
  expiresAtUtc: string;
  attemptsRemaining: number;
};

export type LanDeviceKind = "unknown" | "desktop" | "laptop" | "phone";
export type LanDeviceIconChoice = "auto" | Exclude<LanDeviceKind, "unknown">;
type LanDevicePresentation = {
  deviceKind?: LanDeviceKind;
  detectedDeviceKind?: LanDeviceKind;
  deviceKindOverride?: LanDeviceIconChoice;
};

export type LanShareStatus = LanDevicePresentation & {
  enabled: boolean;
  running: boolean;
  port: number;
  deviceId: string;
  deviceAlias: string;
  certificateFingerprint: string;
  inboxFolder: string;
  maxIncomingFileSizeBytes: number;
  maxParallelDeliveries: number;
  pairingCode: LanPairingCode;
  localUrls: string[];
  error: string;
};

export type LanPeer = LanDevicePresentation & {
  deviceId: string;
  alias: string;
  baseUrl: string;
  certificateFingerprint: string;
  lastSeenAtUtc: string | null;
  online: boolean;
  paired: boolean;
  pairingAvailable: boolean;
};

export type LanConversation = LanDevicePresentation & {
  id: string;
  title: string;
  kind: "group" | "direct";
  lastMessage: string;
  lastMessageAtUtc: string | null;
  unreadCount: number;
  online: boolean;
};

export type LanAttachment = {
  id: string;
  name: string;
  mimeType: string;
  sizeBytes: number;
  sha256: string;
  localPath: string;
  status: string;
};

export type LanDelivery = {
  targetDeviceId: string;
  targetAlias: string;
  status: string;
  attemptCount: number;
  lastError: string;
  deliveredAtUtc: string | null;
  transferredBytes: number;
  totalBytes: number;
};

export type LanMessage = {
  id: string;
  conversationId: string;
  senderDeviceId: string;
  senderAlias: string;
  direction: "incoming" | "outgoing";
  targetKind: "group" | "direct";
  text: string;
  status: string;
  createdAtUtc: string;
  receivedAtUtc: string | null;
  isRead: boolean;
  attachments: LanAttachment[];
  deliveries: LanDelivery[];
};

export type LanConfigUpdate = {
  enabled: boolean;
  deviceAlias?: string;
  port?: number;
  inboxFolder?: string;
  maxIncomingFileSizeBytes?: number;
  maxParallelDeliveries?: number;
  deviceKindOverride?: LanDeviceIconChoice;
  peerDeviceKindOverrides?: Record<string, LanDeviceIconChoice>;
};

export const lanShareApi = {
  getStatus(): Promise<LanShareStatus> {
    return callHost<LanShareStatus>(HostBridgeMethods.LanStatusGet);
  },
  updateConfig(payload: LanConfigUpdate): Promise<LanShareStatus> {
    return callHost<LanShareStatus>(HostBridgeMethods.LanConfigUpdate, payload);
  },
  refreshPairingCode(): Promise<LanPairingCode> {
    return callHost<LanPairingCode>(HostBridgeMethods.LanPairingCodeRefresh);
  },
  listPeers(): Promise<LanPeer[]> {
    return callHost<LanPeer[]>(HostBridgeMethods.LanPeersList);
  },
  discoverPeers(): Promise<LanPeer[]> {
    return callHost<LanPeer[]>(HostBridgeMethods.LanPeersDiscover);
  },
  pair(payload: { deviceId: string; pairingCode: string }): Promise<LanPeer> {
    return callHost<LanPeer>(HostBridgeMethods.LanPeerPair, payload);
  },
  forget(deviceId: string): Promise<void> {
    return callHost<void>(HostBridgeMethods.LanPeerForget, { deviceId });
  },
  listConversations(): Promise<LanConversation[]> {
    return callHost<LanConversation[]>(HostBridgeMethods.LanConversationsList);
  },
  listMessages(conversationId: string, limit = 200): Promise<LanMessage[]> {
    return callHost<LanMessage[]>(HostBridgeMethods.LanMessagesList, { conversationId, limit });
  },
  deleteMessages(conversationId: string, messageIds: string[]): Promise<{ ok: boolean; deleted: number }> {
    return callHost<{ ok: boolean; deleted: number }>(HostBridgeMethods.LanMessagesDelete, { conversationId, messageIds });
  },
  send(payload: { conversationId: string; text: string; filePaths: string[] }): Promise<LanMessage> {
    return callHost<LanMessage>(HostBridgeMethods.LanMessageSend, payload);
  },
  sendClipItems(ids: string[], conversationId = "all"): Promise<LanMessage> {
    return callHost<LanMessage>(HostBridgeMethods.LanClipItemsSend, { ids, conversationId });
  },
  retry(messageId: string): Promise<void> {
    return callHost<void>(HostBridgeMethods.LanMessageRetry, { messageId });
  },
  cancel(messageId: string): Promise<void> {
    return callHost<void>(HostBridgeMethods.LanMessageCancel, { messageId });
  },
  markRead(conversationId: string): Promise<void> {
    return callHost<void>(HostBridgeMethods.LanConversationRead, { conversationId });
  },
  openAttachment(attachmentId: string): Promise<void> {
    return callHost<void>(HostBridgeMethods.LanAttachmentOpen, { attachmentId });
  },
  revealAttachment(attachmentId: string): Promise<void> {
    return callHost<void>(HostBridgeMethods.LanAttachmentReveal, { attachmentId });
  }
};
