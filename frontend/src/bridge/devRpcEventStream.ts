import { isTauriClipHost } from "../core/clipHostEnvironment";
import { getDevRpcEventsEndpoint } from "../core/localBackendEndpoint";
import { deliverHostPushEnvelope } from "./hostEvents";

let eventSource: EventSource | null = null;

/**
 * Browser dev: subscribe to unsolicited host pushes via Debug HTTP SSE (:rpcPort/api/events).
 */
export function initDevRpcEventStream(endpoint?: string): void {
  if ((window as unknown as { __CLIPHOST_NATIVE_PUSH__?: boolean }).__CLIPHOST_NATIVE_PUSH__) {
    closeDevRpcEventStream();
    return;
  }
  // Older native hosts without direct pushes and browser development use SSE.
  if (import.meta.env.PROD || (window.chrome?.webview?.postMessage && !isTauriClipHost())) {
    return;
  }

  closeDevRpcEventStream();

  try {
    eventSource = new EventSource(endpoint ?? getDevRpcEventsEndpoint());
    eventSource.onmessage = (event) => {
      try {
        deliverHostPushEnvelope(event.data);
      } catch {
        // Ignore malformed SSE payloads.
      }
    };
    eventSource.onerror = () => {
      if (import.meta.env.DEV) {
        console.warn("[ClipHost] dev RPC event stream disconnected (is ClipHost running?)");
      }
    };
  } catch (error) {
    if (import.meta.env.DEV) {
      console.warn("[ClipHost] dev RPC event stream unavailable", error);
    }
  }
}

export function closeDevRpcEventStream(): void {
  if (eventSource) {
    eventSource.close();
    eventSource = null;
  }
}
