import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode
} from "react";
import { createPortal } from "react-dom";
import {
  isCopyToastOverlayRoute,
  postCopyToastOverlayContentBounds,
  postCopyToastOverlayDismiss,
  postCopyToastOverlayHover,
  postCopyToastOverlayIdle,
  postCopyToastOverlayOpenEdit,
  subscribeClipHostToast
} from "../core/clipHostToast";
import type { ClipItemDto } from "../core/apiClient";
import { getClipKindDisplayLabel } from "../core/clipKindUi";
import { ClipListItemPreviewRow } from "./ClipListItemPreviewRow";
import { ToastClipItemCard } from "./ToastClipItemCard";

export type ToastKind = "success" | "error" | "info" | "warning";

export type ToastPlacement = "top-right" | "bottom-center" | "bottom-right";

/** Bottom-anchored placements share enter/exit stack chrome. */
export function isBottomToastPlacement(placement: ToastPlacement): boolean {
  return placement === "bottom-center" || placement === "bottom-right";
}

/** Overlay HWND toasts (copy tip + host popup) — any placement on the overlay route. */
export function isOverlayToastPlacement(placement: ToastPlacement): boolean {
  return isCopyToastOverlayRoute() || isBottomToastPlacement(placement);
}

export type ToastInput = {
  message?: string;
  kind?: ToastKind;
  durationMs?: number;
  title?: string;
  source?: "app" | "host";
  placement?: ToastPlacement;
  clipItem?: ClipItemDto;
};

type ToastPhase = "entering" | "active" | "exiting";

type ToastRecord = {
  id: string;
  message?: string;
  kind: ToastKind;
  durationMs: number;
  title?: string;
  source: "app" | "host";
  placement: ToastPlacement;
  clipItem?: ClipItemDto;
  phase?: ToastPhase;
};

type ToastContextValue = {
  showToast: (input: ToastInput) => string;
  dismissToast: (id: string) => void;
};

const ToastContext = createContext<ToastContextValue | null>(null);

const DEFAULT_DURATION_MS = 3200;
const MAX_VISIBLE_TOP_TOASTS = 4;
const MAX_VISIBLE_BOTTOM_TOASTS = 5;
const BOTTOM_TOAST_EXIT_MS = 380;

let toastIdCounter = 0;

function nextToastId(): string {
  toastIdCounter += 1;
  return `toast-${toastIdCounter}`;
}

/**
 * Layout box in client coordinates, ignoring CSS enter/exit transforms.
 * offsetWidth/Height + offsetLeft/Top follow flex layout; getBoundingClientRect does not.
 */
function measureToastLayoutBox(
  el: HTMLElement
): { left: number; top: number; right: number; bottom: number } | null {
  const width = el.offsetWidth;
  const height = el.offsetHeight;
  if (width < 1 || height < 1) {
    return null;
  }

  const parent = el.offsetParent;
  if (parent instanceof HTMLElement) {
    const parentRect = parent.getBoundingClientRect();
    const left = parentRect.left + parent.clientLeft + el.offsetLeft;
    const top = parentRect.top + parent.clientTop + el.offsetTop;
    return { left, top, right: left + width, bottom: top + height };
  }

  const visual = el.getBoundingClientRect();
  return {
    left: visual.left,
    top: visual.top,
    right: visual.left + width,
    bottom: visual.top + height
  };
}

function getToastPortalRoot(placement: ToastPlacement): HTMLElement {
  if (isOverlayToastPlacement(placement)) {
    const overlayRoot = document.querySelector(".copy-toast-overlay-root");
    if (overlayRoot instanceof HTMLElement) {
      return overlayRoot;
    }
  }

  return document.body;
}

function ToastKindIcon(props: { kind: ToastKind }): JSX.Element {
  const { kind } = props;
  if (kind === "success") {
    return (
      <svg className="cliphost-toast__icon-svg" viewBox="0 0 20 20" aria-hidden="true">
        <path
          fill="currentColor"
          d="M10 1.5a8.5 8.5 0 1 0 0 17 8.5 8.5 0 0 0 0-17Zm3.8 6.2a.75.75 0 0 1 0 1.06l-4.25 4.25a.75.75 0 0 1-1.06 0l-2-2a.75.75 0 1 1 1.06-1.06L9.5 10.44l3.74-3.74a.75.75 0 0 1 1.06 0Z"
        />
      </svg>
    );
  }
  if (kind === "error") {
    return (
      <svg className="cliphost-toast__icon-svg" viewBox="0 0 20 20" aria-hidden="true">
        <path
          fill="currentColor"
          d="M10 1.5a8.5 8.5 0 1 0 0 17 8.5 8.5 0 0 0 0-17Zm.75 4.5a.75.75 0 0 0-1.5 0v4.25a.75.75 0 0 0 1.5 0V6Zm0 7.5a.75.75 0 1 0 0-1.5.75.75 0 0 0 0 1.5Z"
        />
      </svg>
    );
  }
  if (kind === "warning") {
    return (
      <svg className="cliphost-toast__icon-svg" viewBox="0 0 20 20" aria-hidden="true">
        <path
          fill="currentColor"
          d="M10 2.25a1 1 0 0 1 .87.5l6.5 11.5a1 1 0 0 1-.87 1.5H3.5a1 1 0 0 1-.87-1.5l6.5-11.5a1 1 0 0 1 .87-.5Zm0 4.25a.75.75 0 0 0-.75.75v4a.75.75 0 0 0 1.5 0v-4a.75.75 0 0 0-.75-.75Zm0 7.25a.75.75 0 0 0 0 1.5.75.75 0 0 0 0-1.5Z"
        />
      </svg>
    );
  }
  return (
    <svg className="cliphost-toast__icon-svg" viewBox="0 0 20 20" aria-hidden="true">
      <path
        fill="currentColor"
        d="M10 1.5a8.5 8.5 0 1 0 0 17 8.5 8.5 0 0 0 0-17Zm.75 5.25a.75.75 0 0 0-1.5 0v-.5a.75.75 0 0 0 1.5 0v.5Zm-.75 3.25a.75.75 0 0 0 0 1.5.75.75 0 0 0 0-1.5Zm0 3.5a.75.75 0 0 0 0 1.5.75.75 0 0 0 0-1.5Z"
      />
    </svg>
  );
}

export function ToastProvider({ children }: { children: ReactNode }): JSX.Element {
  const [toasts, setToasts] = useState<ToastRecord[]>([]);
  const timersRef = useRef<Map<string, number>>(new Map());
  const exitTimersRef = useRef<Map<string, number>>(new Map());
  const pausedRef = useRef<Map<string, { remainingMs: number; pausedAt: number }>>(new Map());
  const hoveredToastIdsRef = useRef<Set<string>>(new Set());
  const menuToastIdsRef = useRef<Set<string>>(new Set());
  const pendingDismissIdsRef = useRef<Set<string>>(new Set());
  const toastsRef = useRef<ToastRecord[]>([]);
  const prevHadActiveBottomRef = useRef(false);
  const explicitOverlayDismissRef = useRef(false);

  useEffect(() => {
    toastsRef.current = toasts;
  }, [toasts]);

  useLayoutEffect(() => {
    const hasActiveOverlayToast = toasts.some(
      (toast) => isOverlayToastPlacement(toast.placement) && toast.phase !== "exiting"
    );
    const hadActiveBottom = prevHadActiveBottomRef.current;
    prevHadActiveBottomRef.current = hasActiveOverlayToast;
    if (hasActiveOverlayToast) {
      explicitOverlayDismissRef.current = false;
    }

    if (isCopyToastOverlayRoute()) {
      document.documentElement.classList.toggle(
        "cliphost-copy-toast-overlay--active",
        hasActiveOverlayToast
      );
      const overlayRoot = document.querySelector(".copy-toast-overlay-root");
      overlayRoot?.classList.toggle("copy-toast-overlay-root--active", hasActiveOverlayToast);
    }

    if (hadActiveBottom && !hasActiveOverlayToast && isCopyToastOverlayRoute()) {
      if (explicitOverlayDismissRef.current) {
        postCopyToastOverlayDismiss();
      } else {
        postCopyToastOverlayIdle();
      }
      explicitOverlayDismissRef.current = false;
    }
  }, [toasts]);

  const clearTimer = useCallback((id: string): void => {
    const timer = timersRef.current.get(id);
    if (timer != null) {
      window.clearTimeout(timer);
      timersRef.current.delete(id);
    }
  }, []);

  const clearExitTimer = useCallback((id: string): void => {
    const timer = exitTimersRef.current.get(id);
    if (timer != null) {
      window.clearTimeout(timer);
      exitTimersRef.current.delete(id);
    }
  }, []);

  const removeToast = useCallback((id: string): void => {
    clearTimer(id);
    clearExitTimer(id);
    pausedRef.current.delete(id);
    hoveredToastIdsRef.current.delete(id);
    menuToastIdsRef.current.delete(id);
    pendingDismissIdsRef.current.delete(id);
    setToasts((prev) => prev.filter((toast) => toast.id !== id));
  }, [clearTimer, clearExitTimer]);

  const finalizeBottomDismiss = useCallback(
    (id: string): void => {
      clearExitTimer(id);
      const timer = window.setTimeout(() => removeToast(id), BOTTOM_TOAST_EXIT_MS);
      exitTimersRef.current.set(id, timer);
    },
    [clearExitTimer, removeToast]
  );

  const dismissToast = useCallback(
    (id: string, reason: "explicit" | "timeout" = "explicit"): void => {
      if (reason === "timeout" && (hoveredToastIdsRef.current.has(id) || menuToastIdsRef.current.has(id))) {
        pendingDismissIdsRef.current.add(id);
        clearTimer(id);
        const state = pausedRef.current.get(id);
        if (state) {
          pausedRef.current.set(id, { remainingMs: 0, pausedAt: Date.now() });
        }
        return;
      }

      if (reason === "explicit" && isCopyToastOverlayRoute()) {
        explicitOverlayDismissRef.current = true;
      }
      clearTimer(id);
      pausedRef.current.delete(id);
      hoveredToastIdsRef.current.delete(id);
      menuToastIdsRef.current.delete(id);
      pendingDismissIdsRef.current.delete(id);
      const target = toastsRef.current.find((toast) => toast.id === id);
      if (target && (isBottomToastPlacement(target.placement) || isCopyToastOverlayRoute())) {
        setToasts((prev) =>
          prev.map((toast) =>
            toast.id === id ? { ...toast, phase: "exiting" as ToastPhase } : toast
          )
        );
        finalizeBottomDismiss(id);
        return;
      }

      removeToast(id);
    },
    [clearTimer, finalizeBottomDismiss, removeToast]
  );

  const scheduleDismiss = useCallback(
    (id: string, durationMs: number): void => {
      clearTimer(id);
      const timer = window.setTimeout(() => dismissToast(id, "timeout"), durationMs);
      timersRef.current.set(id, timer);
      pausedRef.current.set(id, { remainingMs: durationMs, pausedAt: Date.now() });
    },
    [clearTimer, dismissToast]
  );

  const pauseToastTimer = useCallback((id: string): void => {
    const state = pausedRef.current.get(id);
    if (!state) {
      return;
    }

    const timer = timersRef.current.get(id);
    if (timer == null) {
      return;
    }

    window.clearTimeout(timer);
    timersRef.current.delete(id);
    const elapsed = Date.now() - state.pausedAt;
    const remainingMs = Math.max(0, state.remainingMs - elapsed);
    pausedRef.current.set(id, { remainingMs, pausedAt: Date.now() });
  }, []);

  const resumeToastTimer = useCallback(
    (id: string): void => {
      if (pendingDismissIdsRef.current.has(id)) {
        pendingDismissIdsRef.current.delete(id);
        const target = toastsRef.current.find((toast) => toast.id === id);
        if (target && (isBottomToastPlacement(target.placement) || isCopyToastOverlayRoute())) {
          setToasts((prev) =>
            prev.map((toast) =>
              toast.id === id ? { ...toast, phase: "exiting" as ToastPhase } : toast
            )
          );
          finalizeBottomDismiss(id);
          return;
        }
        removeToast(id);
        return;
      }

      const state = pausedRef.current.get(id);
      if (!state) {
        return;
      }

      if (state.remainingMs <= 0) {
        dismissToast(id, "timeout");
        return;
      }

      pausedRef.current.set(id, { remainingMs: state.remainingMs, pausedAt: Date.now() });
      scheduleDismiss(id, state.remainingMs);
    },
    [dismissToast, finalizeBottomDismiss, removeToast, scheduleDismiss]
  );

  const maxVisibleForPlacement = (placement: ToastPlacement): number =>
    isBottomToastPlacement(placement) || isCopyToastOverlayRoute()
      ? MAX_VISIBLE_BOTTOM_TOASTS
      : MAX_VISIBLE_TOP_TOASTS;

  const showToast = useCallback(
    (input: ToastInput): string => {
      const id = nextToastId();
      const placement = input.placement ?? "top-right";
      const newestFirst = isCopyToastOverlayRoute() && placement === "bottom-center";
      const useStackChrome =
        isBottomToastPlacement(placement) || (isCopyToastOverlayRoute() && placement === "top-right");
      const record: ToastRecord = {
        id,
        message: input.message?.trim() || undefined,
        kind: input.kind ?? "info",
        durationMs: input.durationMs ?? DEFAULT_DURATION_MS,
        title: input.title?.trim() || undefined,
        source: input.source ?? "app",
        placement,
        clipItem: input.clipItem,
        phase: useStackChrome ? "entering" : "active"
      };
      if (!record.message && !record.clipItem) {
        return id;
      }

      const overflowExitIds: string[] = [];
      setToasts((prev) => {
        const samePlacement = prev.filter((t) => t.placement === record.placement);
        const other = prev.filter((t) => t.placement !== record.placement);
        const maxVisible = maxVisibleForPlacement(record.placement);

        if (useStackChrome) {
          let updatedSame = [...samePlacement];
          const active = updatedSame.filter((t) => t.phase !== "exiting");
          if (active.length >= maxVisible) {
            const oldest = newestFirst ? active[active.length - 1] : active[0];
            overflowExitIds.push(oldest.id);
            updatedSame = updatedSame.map((t) =>
              t.id === oldest.id ? { ...t, phase: "exiting" as ToastPhase } : t
            );
          }
          return newestFirst ? [...other, record, ...updatedSame] : [...other, ...updatedSame, record];
        }

        const nextPlacement = [...samePlacement, record];
        if (nextPlacement.length > maxVisible) {
          const overflow = nextPlacement.length - maxVisible;
          for (let i = 0; i < overflow; i += 1) {
            const overflowId = nextPlacement[i].id;
            clearTimer(overflowId);
            clearExitTimer(overflowId);
            pausedRef.current.delete(overflowId);
            hoveredToastIdsRef.current.delete(overflowId);
            pendingDismissIdsRef.current.delete(overflowId);
          }
          return [...other, ...nextPlacement.slice(overflow)];
        }
        return [...other, ...nextPlacement];
      });

      for (const overflowId of overflowExitIds) {
        clearTimer(overflowId);
        menuToastIdsRef.current.delete(overflowId);
        pausedRef.current.delete(overflowId);
        pendingDismissIdsRef.current.delete(overflowId);
        finalizeBottomDismiss(overflowId);
      }

      // durationMs <= 0 means permanent (DEV overlay CSS tuning); skip auto-dismiss.
      if (Number.isFinite(record.durationMs) && record.durationMs > 0) {
        scheduleDismiss(id, record.durationMs);
      }
      return id;
    },
    [clearExitTimer, clearTimer, finalizeBottomDismiss, scheduleDismiss]
  );

  useEffect(() => {
    return subscribeClipHostToast((detail) => {
      showToast({
        message: detail.message,
        kind: detail.kind,
        title: detail.title,
        durationMs: detail.durationMs,
        source: "host",
        placement: detail.placement ?? "top-right",
        clipItem: detail.clipItem
      });
    });
  }, [showToast]);

  useEffect(() => {
    if (!isCopyToastOverlayRoute()) {
      return;
    }

    const onKeyDown = (event: KeyboardEvent): void => {
      if (event.key !== "Escape") {
        return;
      }
      const activeBottom = toastsRef.current.filter(
        (toast) => toast.placement === "bottom-center" && toast.phase !== "exiting"
      );
      if (activeBottom.length === 0) {
        return;
      }
      event.preventDefault();
      for (const toast of activeBottom) {
        dismissToast(toast.id);
      }
      postCopyToastOverlayDismiss();
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [dismissToast]);

  useEffect(() => {
    const timers = timersRef.current;
    const exitTimers = exitTimersRef.current;
    return () => {
      for (const timer of timers.values()) {
        window.clearTimeout(timer);
      }
      timers.clear();
      for (const timer of exitTimers.values()) {
        window.clearTimeout(timer);
      }
      exitTimers.clear();
      pausedRef.current.clear();
      hoveredToastIdsRef.current.clear();
      pendingDismissIdsRef.current.clear();
    };
  }, []);

  const pauseToastHover = useCallback(
    (id: string): void => {
      hoveredToastIdsRef.current.add(id);
      pauseToastTimer(id);
    },
    [pauseToastTimer]
  );

  const resumeToastHover = useCallback(
    (id: string): void => {
      hoveredToastIdsRef.current.delete(id);
      if (!menuToastIdsRef.current.has(id)) resumeToastTimer(id);
    },
    [resumeToastTimer]
  );

  const setToastContextMenuOpen = useCallback((id: string, open: boolean): void => {
    if (open) {
      const toast = toastsRef.current.find((item) => item.id === id);
      if (!toast || toast.phase === "exiting") return;
      menuToastIdsRef.current.add(id);
      pauseToastTimer(id);
    } else if (menuToastIdsRef.current.delete(id) && !hoveredToastIdsRef.current.has(id)) {
      resumeToastTimer(id);
    }
  }, [pauseToastTimer, resumeToastTimer]);

  const value = useMemo(() => ({ showToast, dismissToast }), [showToast, dismissToast]);

  const markToastActive = useCallback((id: string): void => {
    setToasts((prev) =>
      prev.map((toast) =>
        toast.id === id && toast.phase === "entering" ? { ...toast, phase: "active" } : toast
      )
    );
  }, []);

  return (
    <ToastContext.Provider value={value}>
      {children}
      <ToastViewport
        placement="top-right"
        toasts={toasts.filter((t) => t.placement === "top-right")}
        onDismiss={dismissToast}
        onPauseHover={pauseToastHover}
        onResumeHover={resumeToastHover}
        onContextMenuOpenChange={setToastContextMenuOpen}
        onEnterAnimationEnd={markToastActive}
        onExitAnimationEnd={removeToast}
      />
      <ToastViewport
        placement="bottom-center"
        toasts={toasts.filter((t) => t.placement === "bottom-center")}
        onDismiss={dismissToast}
        onPauseHover={pauseToastHover}
        onResumeHover={resumeToastHover}
        onContextMenuOpenChange={setToastContextMenuOpen}
        onEnterAnimationEnd={markToastActive}
        onExitAnimationEnd={removeToast}
      />
      <ToastViewport
        placement="bottom-right"
        toasts={toasts.filter((t) => t.placement === "bottom-right")}
        onDismiss={dismissToast}
        onPauseHover={pauseToastHover}
        onResumeHover={resumeToastHover}
        onContextMenuOpenChange={setToastContextMenuOpen}
        onEnterAnimationEnd={markToastActive}
        onExitAnimationEnd={removeToast}
      />
    </ToastContext.Provider>
  );
}

export function useToast(): ToastContextValue {
  const context = useContext(ToastContext);
  if (!context) {
    throw new Error("useToast must be used within ToastProvider");
  }
  return context;
}

function ToastViewport({
  placement,
  toasts,
  onDismiss,
  onPauseHover,
  onResumeHover,
  onContextMenuOpenChange,
  onEnterAnimationEnd,
  onExitAnimationEnd
}: {
  placement: ToastPlacement;
  toasts: ToastRecord[];
  onDismiss: (id: string) => void;
  onPauseHover: (id: string) => void;
  onResumeHover: (id: string) => void;
  onContextMenuOpenChange: (id: string, open: boolean) => void;
  onEnterAnimationEnd: (id: string) => void;
  onExitAnimationEnd?: (id: string) => void;
}): JSX.Element | null {
  const [hoveredId, setHoveredId] = useState<string | null>(null);
  const [viewportHovered, setViewportHovered] = useState(false);
  const [menuToastIds, setMenuToastIds] = useState<Set<string>>(new Set());
  const onMenuOpenChange = useCallback((id: string, open: boolean): void => {
    setMenuToastIds((previous) => {
      const next = new Set(previous);
      if (open) next.add(id); else next.delete(id);
      return next;
    });
    onContextMenuOpenChange(id, open);
  }, [onContextMenuOpenChange]);
  const viewportRef = useRef<HTMLDivElement | null>(null);
  const lastPostedBoundsRef = useRef<string>("");
  const stackPositionsRef = useRef<Map<string, number>>(new Map());
  const stackAnimationsRef = useRef<Map<string, Animation>>(new Map());

  useLayoutEffect(() => {
    const root = viewportRef.current;
    const positions = new Map<string, number>();
    const animations = stackAnimationsRef.current;
    if (root && placement === "bottom-center" && isCopyToastOverlayRoute()) {
      // The native HWND grows upward while its screen bottom stays fixed.
      // Bottom-relative layout distances ignore that resize and card animations.
      const bottom = root.getBoundingClientRect().bottom;
      const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
      for (const card of root.querySelectorAll<HTMLElement>(".cliphost-toast[data-toast-id]")) {
        const id = card.dataset.toastId!;
        const box = measureToastLayoutBox(card);
        if (!box) continue;
        const distance = bottom - box.bottom;
        positions.set(id, distance);
        const previous = stackPositionsRef.current.get(id);
        if (reducedMotion) {
          animations.get(id)?.cancel();
          animations.delete(id);
        } else if (previous !== undefined && Math.abs(distance - previous) > 0.5) {
          // Preserve a partially completed move when copies arrive rapidly.
          const translate = getComputedStyle(card).translate.split(/\s+/);
          const currentY = parseFloat(translate[1] ?? "0") || 0;
          animations.get(id)?.cancel();
          const animation = card.animate([
            { translate: `0 ${distance - previous + currentY}px` },
            { translate: "0 0" }
          ], { duration: 220, easing: "cubic-bezier(0.22, 1, 0.36, 1)" });
          animations.set(id, animation);
          animation.onfinish = () => {
            if (animations.get(id) === animation) animations.delete(id);
          };
        }
      }
    }
    for (const [id, animation] of animations) {
      if (!positions.has(id)) {
        animation.cancel();
        animations.delete(id);
      }
    }
    stackPositionsRef.current = positions;
  }, [placement, toasts]);

  useLayoutEffect(() => {
    const animations = stackAnimationsRef.current;
    return () => { for (const animation of animations.values()) animation.cancel(); animations.clear(); };
  }, []);

  useEffect(() => {
    if (!viewportHovered) {
      return;
    }
    // New cards do not cause pointerenter while the pointer stays on the strip.
    for (const toast of toasts) {
      if (toast.phase !== "exiting") {
        onPauseHover(toast.id);
      }
    }
  }, [onPauseHover, toasts, viewportHovered]);

  const reportContentBounds = useCallback((): void => {
    if (!isOverlayToastPlacement(placement) || !isCopyToastOverlayRoute()) {
      return;
    }

    const root = viewportRef.current;
    if (!root) {
      return;
    }

    // Prefer layout boxes for cards: getBoundingClientRect follows enter/exit transforms
    // (translateY/scale) and made the host HWND height chase the animation every frame.
    const toastCards = root.querySelectorAll<HTMLElement>(
      ".cliphost-toast:not(.cliphost-toast--exit)"
    );
    const floatingChrome = root.querySelectorAll<HTMLElement>(
      ".cliphost-toast__actions, .clip-context-menu"
    );
    if (toastCards.length === 0 && floatingChrome.length === 0) {
      return;
    }

    let minLeft = Number.POSITIVE_INFINITY;
    let minTop = Number.POSITIVE_INFINITY;
    let maxRight = Number.NEGATIVE_INFINITY;
    let maxBottom = Number.NEGATIVE_INFINITY;

    const union = (left: number, top: number, right: number, bottom: number): void => {
      minLeft = Math.min(minLeft, left);
      minTop = Math.min(minTop, top);
      maxRight = Math.max(maxRight, right);
      maxBottom = Math.max(maxBottom, bottom);
    };

    for (const el of toastCards) {
      const box = measureToastLayoutBox(el);
      if (!box) {
        continue;
      }
      union(box.left, box.top, box.right, box.bottom);
    }

    for (const el of floatingChrome) {
      if (el.closest(".cliphost-toast--exit")) continue;
      const rect = el.getBoundingClientRect();
      if (rect.width < 1 || rect.height < 1) {
        continue;
      }
      union(rect.left, rect.top, rect.right, rect.bottom);
    }

    if (
      !Number.isFinite(minLeft) ||
      !Number.isFinite(minTop) ||
      !Number.isFinite(maxRight) ||
      !Number.isFinite(maxBottom)
    ) {
      return;
    }

    const bounds = {
      left: minLeft,
      top: minTop,
      width: Math.max(1, maxRight - minLeft),
      height: Math.max(1, maxBottom - minTop)
    };
    const key = [
      Math.round(bounds.left),
      Math.round(bounds.top),
      Math.round(bounds.width),
      Math.round(bounds.height)
    ].join(",");
    if (key === lastPostedBoundsRef.current) {
      return;
    }
    lastPostedBoundsRef.current = key;
    postCopyToastOverlayContentBounds(bounds);
  }, [placement]);

  useEffect(() => {
    if (!isOverlayToastPlacement(placement) || !isCopyToastOverlayRoute() || toasts.length === 0) {
      return;
    }

    const root = viewportRef.current;
    if (!root) {
      return;
    }

    let raf = 0;
    const schedule = (): void => {
      if (raf !== 0) {
        return;
      }
      raf = window.requestAnimationFrame(() => {
        raf = 0;
        reportContentBounds();
      });
    };

    schedule();
    // Observe layout size only — watching transforming toast nodes re-fires every animation frame.
    const observer = new ResizeObserver(schedule);
    observer.observe(root);
    const lane = root.querySelector(".cliphost-toast-lane");
    if (lane) {
      observer.observe(lane);
    }
    for (const child of root.querySelectorAll(
      ".cliphost-toast:not(.cliphost-toast--enter):not(.cliphost-toast--exit), .cliphost-toast__actions, .clip-context-menu"
    )) {
      observer.observe(child);
    }

    window.addEventListener("resize", schedule);
    return () => {
      if (raf !== 0) {
        window.cancelAnimationFrame(raf);
      }
      observer.disconnect();
      window.removeEventListener("resize", schedule);
    };
  }, [placement, reportContentBounds, toasts]);

  if (typeof document === "undefined" || toasts.length === 0) {
    return null;
  }

  const viewportClass =
    placement === "bottom-center"
      ? "cliphost-toast-viewport cliphost-toast-viewport--bottom-center"
      : placement === "bottom-right"
        ? "cliphost-toast-viewport cliphost-toast-viewport--bottom-right"
        : "cliphost-toast-viewport cliphost-toast-viewport--top-right";

          const useBottomChrome = isBottomToastPlacement(placement);
  const useClipItemCard = useBottomChrome || isCopyToastOverlayRoute();

  const pauseAllToasts = (): void => {
    for (const toast of toasts) {
      onPauseHover(toast.id);
    }
  };

  const resumeAllToasts = (): void => {
    for (const toast of toasts) {
      onResumeHover(toast.id);
    }
  };

  const notifyHostHover = (hovered: boolean): void => {
    if (isOverlayToastPlacement(placement) && isCopyToastOverlayRoute()) {
      postCopyToastOverlayHover(hovered);
    }
  };

  const openQuickEditFromToast = (clipItemId: string | undefined): void => {
    const id = clipItemId?.trim();
    if (!id || !isCopyToastOverlayRoute()) {
      return;
    }
    postCopyToastOverlayOpenEdit(id);
  };

  return createPortal(
    <div
      ref={viewportRef}
      className={[
        viewportClass,
        viewportHovered ? "cliphost-toast-viewport--hovered" : ""
      ]
        .filter(Boolean)
        .join(" ")}
      aria-live="polite"
      aria-relevant="additions"
      onPointerEnter={() => {
        setViewportHovered(true);
        pauseAllToasts();
        notifyHostHover(true);
        window.requestAnimationFrame(() => reportContentBounds());
      }}
      onPointerLeave={() => {
        setViewportHovered(false);
        setHoveredId(null);
        resumeAllToasts();
        notifyHostHover(false);
        // Action bar / context menu size can change on leave; remeasure for host HWND.
        window.requestAnimationFrame(() => reportContentBounds());
      }}
    >
      <div
        className={[
          "cliphost-toast-lane",
          placement === "bottom-center" ? "cliphost-toast-lane--bottom-center" : "",
          placement === "bottom-right" ? "cliphost-toast-lane--bottom-right" : "",
          placement === "top-right" && isCopyToastOverlayRoute()
            ? "cliphost-toast-lane--top-right"
            : ""
        ]
          .filter(Boolean)
          .join(" ")}
      >
      {toasts.map((toast) => {
        const isClipPreviewOnly =
          toast.clipItem != null && !toast.title?.trim() && !toast.message?.trim();
        const phaseClass = [
          toast.phase === "entering" ? "cliphost-toast--enter" : "",
          toast.phase === "exiting" ? "cliphost-toast--exit" : ""
        ]
          .filter(Boolean)
          .join(" ");

        if (useClipItemCard && toast.clipItem) {
          return (
            <ToastClipItemCard
              key={toast.id}
              toastId={toast.id}
              kindClass={`cliphost-toast--${toast.kind}`}
              clipItem={toast.clipItem}
              isClipPreviewOnly={isClipPreviewOnly}
              phaseClass={phaseClass}
              paused={hoveredId === toast.id || menuToastIds.has(toast.id)}
              durationMs={toast.durationMs}
              iconSlot={
                isClipPreviewOnly ? null : (
                  <div className="cliphost-toast__icon-wrap" aria-hidden="true">
                    <ToastKindIcon kind={toast.kind} />
                  </div>
                )
              }
              title={toast.title}
              message={toast.message}
              onDismiss={onDismiss}
              onPauseHover={onPauseHover}
              onContextMenuOpenChange={onMenuOpenChange}
              onEnterAnimationEnd={onEnterAnimationEnd}
              onExitAnimationEnd={onExitAnimationEnd}
              onSetHovered={setHoveredId}
            />
          );
        }

        const clipPreviewAriaLabel = toast.clipItem
          ? [
              getClipKindDisplayLabel(toast.clipItem.kind),
              toast.clipItem.displayText?.trim() ||
                toast.clipItem.summary?.trim() ||
                toast.clipItem.title?.trim()
            ]
              .filter(Boolean)
              .join("：")
          : undefined;

        return (
        <article
          key={toast.id}
          data-toast-id={toast.id}
          className={[
            "cliphost-toast",
            `cliphost-toast--${toast.kind}`,
            useBottomChrome ? "cliphost-toast--bottom" : "cliphost-toast--top",
            toast.source === "host" ? "cliphost-toast--from-host" : "",
            toast.clipItem ? "cliphost-toast--has-clip-item" : "",
            isClipPreviewOnly ? "cliphost-toast--clip-preview-only" : "",
            toast.phase === "entering" ? "cliphost-toast--enter" : "",
            toast.phase === "exiting" ? "cliphost-toast--exit" : "",
            hoveredId === toast.id ? "cliphost-toast--paused" : ""
          ]
            .filter(Boolean)
            .join(" ")}
          role="status"
          aria-label={isClipPreviewOnly ? clipPreviewAriaLabel : undefined}
          onAnimationEnd={(event) => {
            if (event.currentTarget !== event.target) {
              return;
            }
            if (event.animationName === "cliphost-toast-bottom-enter") {
              onEnterAnimationEnd(toast.id);
            }
            if (
              event.animationName === "cliphost-toast-bottom-exit" &&
              toast.phase === "exiting" &&
              onExitAnimationEnd
            ) {
              onExitAnimationEnd(toast.id);
            }
          }}
          onPointerEnter={() => {
            setHoveredId(toast.id);
            onPauseHover(toast.id);
          }}
          onFocus={() => {
            setHoveredId(toast.id);
            onPauseHover(toast.id);
          }}
          onContextMenu={(event) => {
            if (!toast.clipItem?.id) {
              return;
            }
            event.preventDefault();
            openQuickEditFromToast(toast.clipItem.id);
          }}
          title={toast.clipItem ? "右键打开专用编辑" : undefined}
        >
          {!isClipPreviewOnly ? <div className="cliphost-toast__glow" aria-hidden="true" /> : null}
          {!isClipPreviewOnly ? (
            <div className="cliphost-toast__icon-wrap" aria-hidden="true">
              <ToastKindIcon kind={toast.kind} />
            </div>
          ) : null}
          <div className="cliphost-toast__content">
            {toast.title ? <div className="cliphost-toast__title">{toast.title}</div> : null}
            {toast.clipItem ? (
              <ClipListItemPreviewRow item={toast.clipItem} hideTitle />
            ) : toast.message ? (
              <div className="cliphost-toast__message">{toast.message}</div>
            ) : null}
          </div>
          <button
            type="button"
            className="cliphost-toast__dismiss"
            aria-label="关闭"
            onClick={() => onDismiss(toast.id)}
          >
            <svg viewBox="0 0 20 20" aria-hidden="true">
              <path
                fill="currentColor"
                d="M6.28 5.22a.75.75 0 0 0-1.06 1.06L8.94 10l-3.72 3.72a.75.75 0 1 0 1.06 1.06L10 11.06l3.72 3.72a.75.75 0 1 0 1.06-1.06L11.06 10l3.72-3.72a.75.75 0 0 0-1.06-1.06L10 8.94 6.28 5.22Z"
              />
            </svg>
          </button>
          {toast.durationMs > 0 ? (
            <div
              className="cliphost-toast__progress"
              style={{ animationDuration: `${toast.durationMs}ms` }}
              aria-hidden="true"
            />
          ) : null}
        </article>
        );
      })}
      </div>
    </div>,
    getToastPortalRoot(placement)
  );
}
