import type { HostPushEnvelope, HostResponse } from "./types";

export type HostEventHandler = (data: unknown) => void;

const eventHandlers = new Map<string, Set<HostEventHandler>>();

export function onHostEvent(eventName: string, handler: HostEventHandler): () => void {
  let set = eventHandlers.get(eventName);
  if (!set) {
    set = new Set();
    eventHandlers.set(eventName, set);
  }

  set.add(handler);
  return () => {
    set?.delete(handler);
  };
}

function dispatchHostEvent(eventName: string, data: unknown): void {
  const set = eventHandlers.get(eventName);
  if (!set) {
    return;
  }

  set.forEach((handler) => {
    try {
      handler(data);
    } catch {
      // Ignore handler failures.
    }
  });
}

export function deliverHostPushEnvelope(raw: unknown): void {
  const msg = (
    typeof raw === "string" ? (JSON.parse(raw) as HostPushEnvelope) : (raw as HostPushEnvelope)
  );
  if (msg.type === "event" && typeof msg.eventName === "string") {
    dispatchHostEvent(msg.eventName, msg.data);
  }
}

export function deliverHostEnvelope(
  pending: Map<string, { resolve: (value: unknown) => void; reject: (error: Error) => void }>,
  raw: unknown
): void {
  const msg = (
    typeof raw === "string" ? (JSON.parse(raw) as HostResponse | HostPushEnvelope) : raw
  ) as HostResponse & HostPushEnvelope;

  if (msg.type === "event" && typeof msg.eventName === "string") {
    dispatchHostEvent(msg.eventName, msg.data);
    return;
  }

  const entry = pending.get(msg.id);
  if (!entry) {
    return;
  }

  pending.delete(msg.id);
  if (msg.ok) {
    entry.resolve(msg.result);
  } else {
    const error = new Error(msg.error?.message ?? "Host error");
    if (msg.error?.code) {
      (error as Error & { code?: string }).code = msg.error.code;
    }
    entry.reject(error);
  }
}
