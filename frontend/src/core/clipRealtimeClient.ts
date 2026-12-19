import { initHostBridge, onBridgeEvent } from "../bridge/hostClient";
import type { ClipItemDto } from "./apiClient";

export type ClipChangedEventPayload = {
  ts?: number;
  op?: "delta" | "reload";
  usedId?: string;
  items?: ClipItemDto[];
  /** Removed ids when op=delta */
  ids?: string[];
};

export type FavoritesChangedEventPayload = {
  ts?: number;
  op?: "delta" | "reload";
  upsertIds?: string[];
  ids?: string[];
};

export type ClipRealtimeHandlers = {
  /** Clip SourceCache mutation hint (optional delta body). */
  onClipChanged?: (payload?: ClipChangedEventPayload) => void;
  /** Active window / foreground process changed (for filter badges). */
  onForegroundProcessChanged?: () => void;
  /** Favorites store changed (DynamicData / SQLite). */
  onFavoritesChanged?: (payload?: FavoritesChangedEventPayload) => void;
};

export interface ClipRealtimeConnection {
  start(): Promise<void>;
  stop(): Promise<void>;
  onreconnecting(handler: () => void): void;
  onreconnected(handler: () => void): void;
  onclose(handler: () => void): void;
}

function asClipChangedPayload(data: unknown): ClipChangedEventPayload | undefined {
  if (!data || typeof data !== "object") {
    return undefined;
  }
  return data as ClipChangedEventPayload;
}

function asFavoritesChangedPayload(data: unknown): FavoritesChangedEventPayload | undefined {
  if (!data || typeof data !== "object") {
    return undefined;
  }
  return data as FavoritesChangedEventPayload;
}

class BridgeRealtimeConnection implements ClipRealtimeConnection {
  private readonly unsubs: Array<() => void> = [];
  private reconnectedHandlers: Array<() => void> = [];
  private closeHandlers: Array<() => void> = [];

  constructor(private readonly handlers: ClipRealtimeHandlers) {}

  async start(): Promise<void> {
    if (this.handlers.onClipChanged) {
      this.unsubs.push(
        onBridgeEvent("clipChanged", (data) => this.handlers.onClipChanged?.(asClipChangedPayload(data)))
      );
    }
    if (this.handlers.onForegroundProcessChanged) {
      this.unsubs.push(
        onBridgeEvent("foregroundProcessChanged", () => this.handlers.onForegroundProcessChanged?.())
      );
    }
    if (this.handlers.onFavoritesChanged) {
      this.unsubs.push(
        onBridgeEvent("favoritesChanged", (data) =>
          this.handlers.onFavoritesChanged?.(asFavoritesChangedPayload(data))
        )
      );
    }

    // Bind inbound after handlers so boot-queue flush cannot drop early pushes.
    initHostBridge();

    this.reconnectedHandlers.forEach((handler) => handler());
  }

  async stop(): Promise<void> {
    this.unsubs.forEach((unsub) => unsub());
    this.unsubs.length = 0;
    this.closeHandlers.forEach((handler) => handler());
  }

  onreconnecting(_handler: () => void): void {
    // Bridge push is in-process; no reconnect churn.
  }

  onreconnected(handler: () => void): void {
    this.reconnectedHandlers.push(handler);
  }

  onclose(handler: () => void): void {
    this.closeHandlers.push(handler);
  }
}

/**
 * Real-time sync via WebView bridge push (prod) or dev SSE (`/api/events`).
 */
export function createClipRealtimeConnection(
  _webSessionId: string,
  handlers: ClipRealtimeHandlers
): ClipRealtimeConnection {
  return new BridgeRealtimeConnection(handlers);
}
