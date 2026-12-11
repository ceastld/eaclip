import { deliverHostEnvelope } from "./hostEvents";

type HostInboundDeliver = (raw: unknown) => void;

let inboundDeliver: HostInboundDeliver | null = null;
let inboundListenerInstalled = false;

function flushQueuedInbound(): void {
  const deliver = inboundDeliver;
  if (!deliver) {
    return;
  }

  const queue = window.__clipHostPushQueue;
  if (!Array.isArray(queue) || queue.length === 0) {
    return;
  }

  while (queue.length > 0) {
    const raw = queue.shift();
    if (raw !== undefined) {
      try {
        deliver(raw);
      } catch {
        // Ignore malformed host payloads.
      }
    }
  }
}

/**
 * Single WebView2 postMessage listener (host uses PostWebMessageAsJson).
 * Boot script may queue pushes until the SPA binds a deliver function.
 */
export function installHostInboundListener(deliver: HostInboundDeliver): void {
  inboundDeliver = deliver;
  window.__clipHostDeliverInbound = deliver;
  flushQueuedInbound();

  if (inboundListenerInstalled || window.__clipHostInboundBootHook) {
    inboundListenerInstalled = true;
    return;
  }

  const webview = window.chrome?.webview;
  if (!webview?.addEventListener) {
    return;
  }

  inboundListenerInstalled = true;
  webview.addEventListener("message", (event: MessageEvent<unknown>) => {
    const activeDeliver = inboundDeliver ?? window.__clipHostDeliverInbound;
    if (!activeDeliver) {
      const queue = window.__clipHostPushQueue;
      if (Array.isArray(queue)) {
        queue.push(event.data);
      }
      return;
    }

    try {
      activeDeliver(event.data);
    } catch {
      // Ignore malformed host payloads.
    }
  });
}

export function bindWebViewInboundDeliver(
  pending: Map<string, { resolve: (value: unknown) => void; reject: (error: Error) => void }>
): HostInboundDeliver {
  const deliver: HostInboundDeliver = (raw) => deliverHostEnvelope(pending, raw);
  window.receiveFromHost = deliver;
  installHostInboundListener(deliver);
  return deliver;
}
