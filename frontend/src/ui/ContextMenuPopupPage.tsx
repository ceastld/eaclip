import { useLayoutEffect, useRef, useState } from "react";
import {
  getNativeContextMenuPopup,
  measureNativeContextMenuWindow,
  NATIVE_CONTEXT_MENU_MARGIN,
  subscribeNativeContextMenuState,
  type NativeContextMenuState
} from "../core/nativeContextMenuPopup";
import { applyUiThemeModeToDocument } from "../core/uiThemeMode";
import { ClipContextMenuContents, type ClipContextMenuEntry } from "./clipContextMenu";
import "./ContextMenuPopupPage.css";

/** A display-only HWND; action closures remain in the source page. */
export function ContextMenuPopupPage(): JSX.Element | null {
  const [state, setState] = useState<NativeContextMenuState | null>(null);
  const latest = useRef<NativeContextMenuState | null>(null);
  const retired = useRef(new Set<string>());
  const consumed = useRef<string | null>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const lastFit = useRef("");
  const pendingFit = useRef<{ key: string } | null>(null);

  useLayoutEffect(() => {
    const root = document.documentElement;
    root.classList.add("cliphost-context-menu-popup");
    const unsubscribe = subscribeNativeContextMenuState((detail) => {
      if (detail === null) {
        if (latest.current) retired.current.add(latest.current.sessionId);
        latest.current = null;
        setState(null);
        return;
      }
      if (!detail || typeof detail.sessionId !== "string" || !detail.sessionId
          || typeof detail.documentId !== "string" || !detail.documentId || !Array.isArray(detail.entries)
          || (detail.theme !== "dark" && detail.theme !== "light")
          || !Number.isFinite(detail.workAreaWidthCss) || detail.workAreaWidthCss < 1
          || !Number.isFinite(detail.workAreaHeightCss) || detail.workAreaHeightCss < 1
          || retired.current.has(detail.sessionId)) return;
      const previous = latest.current;
      if (previous && previous.sessionId !== detail.sessionId) retired.current.add(previous.sessionId);
      latest.current = detail;
      applyUiThemeModeToDocument(detail.theme);
      root.style.setProperty("--context-menu-work-height", `${detail.workAreaHeightCss}px`);
      setState(detail);
    });
    try { void getNativeContextMenuPopup()?.ready().catch((error) => console.warn("Context menu popup ready failed", error)); }
    catch (error) { console.warn("Context menu popup ready failed", error); }
    return () => {
      unsubscribe();
      latest.current = null;
      root.classList.remove("cliphost-context-menu-popup");
      root.style.removeProperty("--context-menu-work-height");
    };
  }, []);

  useLayoutEffect(() => {
    const menu = menuRef.current;
    const api = getNativeContextMenuPopup();
    if (!state || !menu || !api) return;
    let cancelled = false;
    let queued = false;
    const fit = (): void => {
      if (cancelled || latest.current?.sessionId !== state.sessionId) return;
      const size = measureNativeContextMenuWindow(menu, state.workAreaWidthCss, state.workAreaHeightCss);
      const key = `${state.sessionId}|${size.width}|${size.height}`;
      if (lastFit.current === key || pendingFit.current?.key === key) return;
      const request = { key };
      pendingFit.current = request;
      const clearPending = (): void => {
        if (pendingFit.current === request) pendingFit.current = null;
      };
      const failed = (error: unknown): void => {
        clearPending();
        if (!cancelled && latest.current?.sessionId === state.sessionId) console.warn("Context menu popup placement failed", error);
      };
      try {
        void api.fit(state.sessionId, size.width, size.height).then(() => {
          if (pendingFit.current === request && latest.current?.sessionId === state.sessionId) lastFit.current = key;
          clearPending();
        }, failed);
      } catch (error) { failed(error); }
    };
    const schedule = (): void => {
      if (queued || cancelled) return;
      queued = true;
      queueMicrotask(() => {
        queued = false;
        fit();
      });
    };
    const observer = new ResizeObserver(schedule);
    observer.observe(menu);
    for (const child of Array.from(menu.children)) observer.observe(child);
    // The native window is hidden until fit succeeds; its animation frames may be suspended.
    fit();
    return () => { cancelled = true; observer.disconnect(); };
  }, [state]);

  if (!state) return null;
  const choose = (key: string): void => {
    if (latest.current?.sessionId !== state.sessionId || consumed.current === state.sessionId) return;
    const api = getNativeContextMenuPopup();
    if (!api) return;
    consumed.current = state.sessionId;
    try {
      void api.choose(state.sessionId, key).catch((error) => console.warn("Context menu popup selection failed", error));
    } catch (error) { console.warn("Context menu popup selection failed", error); }
  };
  const entries: ClipContextMenuEntry[] = state.entries.map((entry) => entry.kind === "action"
    ? { ...entry, onClick: () => choose(entry.key) } : entry);
  return <div ref={menuRef} className="clip-context-menu" role="menu" aria-label={state.ariaLabel}
    style={{ left: NATIVE_CONTEXT_MENU_MARGIN, top: NATIVE_CONTEXT_MENU_MARGIN }}>
    <ClipContextMenuContents entries={entries} />
  </div>;
}
