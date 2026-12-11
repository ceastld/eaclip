import { useCallback, useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";

/** Persisted in the frontend WebView localStorage (per origin). */
export const PANEL_NAV_WIDTH_STORAGE_KEY = "intellitools.panel.navWidth";

/** Min width: twistie + icon + ~4 CJK label glyphs (13px) before ellipsis. */
export const PANEL_NAV_MIN_WIDTH = 112;
export const PANEL_NAV_MAX_WIDTH = 480;
/** First open when nothing is stored in localStorage. */
export const PANEL_NAV_DEFAULT_WIDTH = 140;

function readStoredWidth(): number {
  try {
    const raw = localStorage.getItem(PANEL_NAV_WIDTH_STORAGE_KEY);
    if (!raw) {
      return PANEL_NAV_DEFAULT_WIDTH;
    }
    const n = Number.parseInt(raw, 10);
    if (!Number.isFinite(n)) {
      return PANEL_NAV_DEFAULT_WIDTH;
    }
    return Math.min(PANEL_NAV_MAX_WIDTH, Math.max(PANEL_NAV_MIN_WIDTH, n));
  } catch {
    return PANEL_NAV_DEFAULT_WIDTH;
  }
}

export function usePanelNavWidth(): {
  navWidth: number;
  onSplitterPointerDown: (ev: ReactPointerEvent<HTMLDivElement>) => void;
} {
  const [navWidth, setNavWidth] = useState(readStoredWidth);
  const dragRef = useRef<{ startX: number; startWidth: number } | null>(null);

  const onSplitterPointerDown = useCallback((ev: ReactPointerEvent<HTMLDivElement>) => {
    ev.preventDefault();
    dragRef.current = { startX: ev.clientX, startWidth: navWidth };
    ev.currentTarget.setPointerCapture(ev.pointerId);
  }, [navWidth]);

  useEffect(() => {
    const onPointerMove = (ev: PointerEvent): void => {
      const drag = dragRef.current;
      if (!drag) {
        return;
      }
      const next = Math.min(
        PANEL_NAV_MAX_WIDTH,
        Math.max(PANEL_NAV_MIN_WIDTH, drag.startWidth + (ev.clientX - drag.startX))
      );
      setNavWidth(next);
    };

    const onPointerUp = (): void => {
      if (!dragRef.current) {
        return;
      }
      dragRef.current = null;
      setNavWidth((w) => {
        try {
          localStorage.setItem(PANEL_NAV_WIDTH_STORAGE_KEY, String(w));
        } catch {
          /* ignore */
        }
        return w;
      });
    };

    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", onPointerUp);
    window.addEventListener("pointercancel", onPointerUp);
    return () => {
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("pointerup", onPointerUp);
      window.removeEventListener("pointercancel", onPointerUp);
    };
  }, []);

  return { navWidth, onSplitterPointerDown };
}
