import { useEffect, useRef, useState } from "react";
import { useLocation, useNavigate } from "react-router-dom";
import { isComposingKeyboardEvent } from "../core/editableDom";
import {
  isClipHostClipboardRoute,
  isClipHostFavoritesRoute,
  isClipHostPrimaryTabRoute,
  switchClipHostPrimaryTab,
  type ClipHostPrimaryTabsApi
} from "../core/clipHostPrimaryTabs";
import { ClipboardPage } from "./ClipboardPage";
import { FavoritesPage } from "./FavoritesPage";

function isInsideModalOrMenu(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) {
    return false;
  }
  return Boolean(
    target.closest(
      '[role="dialog"], [aria-modal="true"], .clip-context-menu, .clip-host-modal, .favorites-add-menu'
    )
  );
}

/**
 * Keeps 剪贴板 + 收藏 mounted while switching titlebar tabs so list/UI state
 * survives. Leaving for settings/help/etc. unmounts this layout (no Outlet).
 *
 * Both pages are eager: a nested lazy/Suspense here shows 「正在打开…」 forever
 * if the chunk stalls, and looks like a frozen host window.
 *
 * Tab / Shift+Tab toggles primary tabs from list focus, filter focus, or
 * host no-focus (via window.__clipHostPrimaryTabs).
 */
export function ClipboardFavoritesKeepAlive(): JSX.Element {
  const { pathname } = useLocation();
  const navigate = useNavigate();
  const pathnameRef = useRef(pathname);
  pathnameRef.current = pathname;

  const showClipboard = isClipHostClipboardRoute(pathname);
  const showFavorites = isClipHostFavoritesRoute(pathname);

  const [clipboardMounted, setClipboardMounted] = useState(showClipboard);
  const [favoritesMounted, setFavoritesMounted] = useState(showFavorites);

  useEffect(() => {
    if (showClipboard) {
      setClipboardMounted(true);
    }
    if (showFavorites) {
      setFavoritesMounted(true);
    }
  }, [showClipboard, showFavorites]);

  useEffect(() => {
    const api: ClipHostPrimaryTabsApi = {
      switchTab: (reverse = false): boolean =>
        switchClipHostPrimaryTab(navigate, pathnameRef.current, reverse)
    };
    window.__clipHostPrimaryTabs = api;
    return () => {
      if (window.__clipHostPrimaryTabs === api) {
        delete window.__clipHostPrimaryTabs;
      }
    };
  }, [navigate]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent): void => {
      if (event.key !== "Tab" || event.ctrlKey || event.altKey || event.metaKey) {
        return;
      }
      if (isComposingKeyboardEvent(event) || event.repeat) {
        return;
      }
      if (!isClipHostPrimaryTabRoute(pathnameRef.current)) {
        return;
      }
      if (isInsideModalOrMenu(event.target)) {
        return;
      }

      event.preventDefault();
      event.stopPropagation();
      switchClipHostPrimaryTab(navigate, pathnameRef.current, event.shiftKey);
    };

    // Capture so filter/search inputs cannot use Tab for focus cycling.
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
    };
  }, [navigate]);

  return (
    <div className="clip-host-primary-tabs">
      {clipboardMounted ? (
        <div
          className="clip-host-primary-tab-panel"
          hidden={!showClipboard}
          aria-hidden={!showClipboard}
        >
          <ClipboardPage />
        </div>
      ) : null}
      {favoritesMounted ? (
        <div
          className="clip-host-primary-tab-panel"
          hidden={!showFavorites}
          aria-hidden={!showFavorites}
        >
          <FavoritesPage />
        </div>
      ) : null}
    </div>
  );
}
