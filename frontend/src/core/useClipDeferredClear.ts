import { useCallback, useEffect, useRef, useState } from "react";

import { clipApi, type ClipDeferredClearState } from "../core/apiClient";

function isActivePending(state: ClipDeferredClearState | null): state is ClipDeferredClearState {
  return state != null && state.clearId.trim().length > 0 && state.itemCount > 0;
}

export function formatClipDeferredClearLabel(state: ClipDeferredClearState): string {
  const scope = state.mode === "all" ? "全部" : "非置顶";
  return `已安排清空${scope}记录（${state.itemCount} 条）`;
}

export function useClipDeferredClear(): {
  pending: ClipDeferredClearState | null;
  secondsLeft: number;
  refreshPending: () => Promise<void>;
  scheduleFromResult: (result: ClipDeferredClearState) => void;
  cancelPending: () => Promise<void>;
} {
  const [pending, setPending] = useState<ClipDeferredClearState | null>(null);
  const [secondsLeft, setSecondsLeft] = useState(0);
  const pendingRef = useRef<ClipDeferredClearState | null>(null);

  const refreshPending = useCallback(async (): Promise<void> => {
    try {
      const next = await clipApi.getPendingDeferredClear();
      const active = isActivePending(next) ? next : null;
      pendingRef.current = active;
      setPending(active);
    } catch {
      pendingRef.current = null;
      setPending(null);
    }
  }, []);

  const scheduleFromResult = useCallback((result: ClipDeferredClearState): void => {
    const active = isActivePending(result) ? result : null;
    pendingRef.current = active;
    setPending(active);
  }, []);

  const cancelPending = useCallback(async (): Promise<void> => {
    const current = pendingRef.current;
    if (!isActivePending(current)) {
      return;
    }

    await clipApi.cancelDeferredClear(current.clearId);
    pendingRef.current = null;
    setPending(null);
  }, []);

  useEffect(() => {
    void refreshPending();
  }, [refreshPending]);

  useEffect(() => {
    if (!isActivePending(pending)) {
      setSecondsLeft(0);
      return;
    }

    const tick = (): void => {
      const remainingMs = pending.expiresAtUnixMs - Date.now();
      if (remainingMs <= 0) {
        setSecondsLeft(0);
        void refreshPending();
        return;
      }

      setSecondsLeft(Math.max(1, Math.ceil(remainingMs / 1000)));
    };

    tick();
    const timer = window.setInterval(tick, 250);
    return () => window.clearInterval(timer);
  }, [pending, refreshPending]);

  return {
    pending: isActivePending(pending) ? pending : null,
    secondsLeft,
    refreshPending,
    scheduleFromResult,
    cancelPending
  };
}
