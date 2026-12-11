import { getLocalWebSocketUrl } from "./localBackendEndpoint";

export type MessageType = "Request" | "Response" | "Event" | "Error" | "Ping" | "Pong";

export interface Envelope<TPayload = unknown> {
  id: string;
  type: MessageType;
  action: string;
  payload?: TPayload;
  ts: string;
}

export interface ClipItemDto {
  id: string;
  title: string;
  summary: string;
  isTop: boolean;
  kind: string;
  sourceProcessName: string;
  createTime: string;
  hasDetails: boolean;
  imageSizeBytes?: number | null;
}

export interface ClipItemDetailDto {
  id: string;
  title: string;
  summary: string;
  kind: string;
  createTime: string;
  isTop: boolean;
  sourceProcessName: string;
  rawJson: string;
  revision?: string;
}

export interface ClipListResponse {
  items: ClipItemDto[];
  total: number;
  skip: number;
  take: number;
  hasMore: boolean;
  nextSkip: number;
}

type PendingResolver = {
  resolve: (value: Envelope) => void;
  reject: (reason?: unknown) => void;
};

function clipWebSocketUrl(clipSessionId: string): string {
  const q = `?sessionId=${encodeURIComponent(clipSessionId)}`;
  return getLocalWebSocketUrl(q);
}

export class WsClient {
  private ws: WebSocket | null = null;
  private activeSocketId = 0;
  private readonly pending: Map<string, PendingResolver> = new Map();
  private requestSeed = 0;
  private reconnectTimer: number | null = null;
  private clipSessionId: string | null = null;
  private readonly listeners: Array<(message: Envelope) => void> = [];
  private readonly statusListeners: Array<(connected: boolean) => void> = [];
  private connected = false;
  private disposed = false;

  connect(clipSessionId: string): void {
    if (this.disposed) {
      return;
    }
    if (this.ws && (this.ws.readyState === WebSocket.OPEN || this.ws.readyState === WebSocket.CONNECTING)) {
      return;
    }

    this.clipSessionId = clipSessionId;
    const socket = new WebSocket(clipWebSocketUrl(clipSessionId));
    const socketId = ++this.activeSocketId;
    this.ws = socket;
    socket.onopen = () => {
      if (socketId !== this.activeSocketId) {
        return;
      }
      if (this.reconnectTimer !== null) {
        window.clearTimeout(this.reconnectTimer);
        this.reconnectTimer = null;
      }
      this.publishConnected(true);
    };

    socket.onclose = () => {
      if (socketId !== this.activeSocketId) {
        return;
      }
      this.publishConnected(false);
      this.scheduleReconnect();
    };

    socket.onerror = () => {
      // Keep status unchanged here; some browsers emit spurious error events
      // even when the socket can still open or reconnect immediately.
    };

    socket.onmessage = (event: MessageEvent<string>) => {
      if (socketId !== this.activeSocketId) {
        return;
      }
      if (!this.connected && socket.readyState === WebSocket.OPEN) {
        this.publishConnected(true);
      }
      const message = JSON.parse(event.data) as Envelope;
      if (message.type === "Response" || message.type === "Error") {
        const resolver = this.pending.get(message.id);
        if (resolver) {
          this.pending.delete(message.id);
          if (message.type === "Error") {
            resolver.reject(message.payload);
          } else {
            resolver.resolve(message);
          }
        }
      }

      this.listeners.forEach((handler) => handler(message));
    };
  }

  onMessage(handler: (message: Envelope) => void): () => void {
    this.listeners.push(handler);
    return () => {
      const idx = this.listeners.indexOf(handler);
      if (idx >= 0) {
        this.listeners.splice(idx, 1);
      }
    };
  }

  onStatusChange(handler: (connected: boolean) => void): () => void {
    this.statusListeners.push(handler);
    // Immediately replay current connection state for new subscribers.
    handler(this.connected);
    return () => {
      const idx = this.statusListeners.indexOf(handler);
      if (idx >= 0) {
        this.statusListeners.splice(idx, 1);
      }
    };
  }

  request<TPayload = unknown>(action: string, payload?: unknown): Promise<Envelope<TPayload>> {
    if (!this.ws || this.ws.readyState !== WebSocket.OPEN) {
      return Promise.reject(new Error("WebSocket is not connected."));
    }

    const id = `req_${Date.now()}_${this.requestSeed++}`;
    const envelope: Envelope = {
      id,
      type: "Request",
      action,
      payload,
      ts: new Date().toISOString()
    };

    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve: resolve as (value: Envelope) => void, reject });
      this.ws!.send(JSON.stringify(envelope));
      window.setTimeout(() => {
        if (this.pending.has(id) && this.ws?.readyState === WebSocket.OPEN) {
          this.pending.delete(id);
          reject(new Error(`Request timeout for action: ${action}`));
        }
      }, 6000);
    });
  }

  private scheduleReconnect(): void {
    if (this.disposed) {
      return;
    }
    if (this.reconnectTimer !== null) {
      window.clearTimeout(this.reconnectTimer);
    }
    this.reconnectTimer = window.setTimeout(() => {
      if (this.clipSessionId) {
        this.connect(this.clipSessionId);
      }
    }, 1500);
  }

  private publishConnected(next: boolean): void {
    if (this.connected === next) {
      return;
    }
    this.connected = next;
    this.statusListeners.forEach((handler) => handler(next));
  }

  dispose(): void {
    this.disposed = true;
    if (this.reconnectTimer !== null) {
      window.clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }

    if (this.ws && (this.ws.readyState === WebSocket.OPEN || this.ws.readyState === WebSocket.CONNECTING)) {
      this.ws.close();
    }

    this.ws = null;
    this.pending.clear();
    this.listeners.length = 0;
    this.statusListeners.length = 0;
    this.publishConnected(false);
  }
}
