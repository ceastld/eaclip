import { useCallback, useEffect, useRef, useState, type MouseEvent } from "react";
import {
  overlayLocalToClient,
  postSuperMenuOverlayIdle,
  resolveMenuAnchorFromHost,
  subscribeClipHostSuperMenuState,
  toSessionSnapshot
} from "../core/clipHostSuperMenu";
import { isDevPreviewShellEnabled } from "../core/clipHostEnvironment";
import { menuApi } from "../core/menuApi";
import { buildSuperMenuDevPreviewSession } from "./superMenuDevPreview";
import { IconControl } from "./IconControl";
import { SuperHub, type SuperHubCategoryId } from "./SuperHub";
import { DEFAULT_SUPER_MENU_STYLE, USE_SUPER_MENU_MOCK, type SuperMenuSessionSnapshot } from "./superMenuTypes";

/**
 * A press is "menu content" when its target (or any ancestor) matches one of
 * these. Anything else is empty space and dismisses the overlay. Covers every
 * real control plus opaque chrome containers (menu columns, clipboard panel,
 * window detail, dev toolbar/launcher). Deliberately EXCLUDES [role="tablist"]
 * / .super-hub-categories so the transparent category band and the gaps inside
 * the opaque category box still count as empty and dismiss.
 */
const INTERACTIVE_SELECTOR = [
  "button",
  "a[href]",
  "input",
  "select",
  "textarea",
  "label",
  '[role="tab"]',
  '[role="button"]',
  '[role="menuitem"]',
  '[role="option"]',
  '[role="slider"]',
  '[role="menu"]',
  '[role="group"]',
  '[contenteditable="true"]',
  ".super-menu-column",
  ".super-hub-clipboard",
  ".super-hub-detail",
  ".super-menu-dev-toolbar",
  ".super-menu-dev-launcher"
].join(",");

const DEV_LAUNCHERS: { id: SuperHubCategoryId; label: string; icon: string; action: string | null }[] = [
  { id: "window", label: "窗口", icon: "fa:Light_WindowRestore", action: "window" },
  { id: "file", label: "文件", icon: "fa:Light_FolderOpen", action: "file" },
  { id: "favor", label: "收藏", icon: "fa:Light_Star", action: "favor" },
  { id: "text", label: "文本", icon: "fa:Light_Font", action: "text" },
  { id: "clipboard", label: "剪贴板", icon: "fa:Light_Clipboard", action: "clipboard" }
];

function buildClipboardStubSession(): SuperMenuSessionSnapshot {
  return {
    sessionId: `clipboard-hub-${Date.now()}`,
    action: "clipboard",
    style: { ...DEFAULT_SUPER_MENU_STYLE },
    root: { items: [], status: "Empty" },
    message: "剪贴板 Hub"
  };
}

function pointerClientFallback(): { x: number; y: number } {
  return {
    x: Math.round(window.innerWidth * 0.5),
    y: Math.round(window.innerHeight * 0.55)
  };
}

/** Transparent fullscreen overlay — Super Hub (categories + window arc). */
export function SuperMenuOverlayPage(): JSX.Element {
  const showDevToolbar = isDevPreviewShellEnabled();
  const [session, setSession] = useState<SuperMenuSessionSnapshot | null>(null);
  const [busy, setBusy] = useState(false);
  const [open, setOpen] = useState(false);
  const [status, setStatus] = useState(
    showDevToolbar ? "Dev Preview：点中间按钮打开对应菜单" : "等待宿主打开…"
  );
  const [hostMenuAnchor, setHostMenuAnchor] = useState<{ x: number; y: number } | null>(null);
  /** Last known FE pointer — preferred when host anchor is missing / invalid. */
  const lastPointerRef = useRef(pointerClientFallback());

  const dismissLocal = useCallback((notifyHost: boolean) => {
    setOpen(false);
    setHostMenuAnchor(null);
    setStatus(notifyHost ? "已关闭" : "已关闭 — 点中间按钮重新打开");
    if (notifyHost) {
      postSuperMenuOverlayIdle();
    }
  }, []);

  const captureOverlayPointer = useCallback((clientX: number, clientY: number): void => {
    // Viewport client coords — SuperMenuTree columns use position:fixed.
    lastPointerRef.current = { x: clientX, y: clientY };
    setHostMenuAnchor({ x: clientX, y: clientY });
  }, []);

  useEffect(() => {
    const onMove = (e: globalThis.MouseEvent): void => {
      lastPointerRef.current = { x: e.clientX, y: e.clientY };
    };
    window.addEventListener("mousemove", onMove, { passive: true });
    return () => window.removeEventListener("mousemove", onMove);
  }, []);

  const openWithSnapshot = useCallback(
    (snap: SuperMenuSessionSnapshot | null, message?: string) => {
      setSession(snap);
      setOpen(true);
      setStatus(
        message?.trim() ||
          (snap ? `Hub · ${snap.root.items.length} 项` : "Hub")
      );
    },
    []
  );

  const createDevSession = useCallback(
    async (action = "window"): Promise<SuperMenuSessionSnapshot | null> => {
      if (action === "clipboard") {
        setStatus("剪贴板 Hub");
        return buildClipboardStubSession();
      }

      setBusy(true);
      try {
        if (USE_SUPER_MENU_MOCK) {
          const snap = buildSuperMenuDevPreviewSession();
          setStatus("Mock Hub 已就绪");
          return { ...snap, action };
        }

        const snap = await menuApi.createSession({ action });
        setStatus(
          snap.message?.trim()
            ? snap.message
            : `${action} · ${snap.root?.items?.length ?? 0} 项`
        );
        return { ...snap, action: snap.action ?? action };
      } catch (err) {
        setStatus((err as Error).message || "创建 Hub 会话失败");
        return null;
      } finally {
        setBusy(false);
      }
    },
    []
  );

  useEffect(() => {
    document.documentElement.classList.add("cliphost-super-menu-overlay");

    const unsubscribe = subscribeClipHostSuperMenuState((detail) => {
      if (!detail.visible) {
        setOpen(false);
        setStatus("等待宿主打开…");
        return;
      }

      const snap = toSessionSnapshot(detail);
      const local = resolveMenuAnchorFromHost(detail);
      const client = local ? overlayLocalToClient(local) : null;
      // Anchor pipeline telemetry (DevTools): host screen anchor -> overlay-local ->
      // viewport client landing, plus the actual devicePixelRatio vs host scale. Used
      // to attribute any cursor/menu offset to a concrete conversion step.
      console.log(
        "[SuperMenuOverlay] anchor host=(",
        detail.anchorScreenX,
        detail.anchorScreenY,
        ") overlayOriginPx=(",
        detail.overlayLeftPx,
        detail.overlayTopPx,
        ") hostDpiScaleX=",
        detail.hostDpiScaleX,
        " devicePixelRatio=",
        window.devicePixelRatio,
        " local=",
        local,
        " client=",
        client
      );
      // Prefer host-converted cursor; fall back to last FE pointer (not viewport center).
      setHostMenuAnchor(client ?? lastPointerRef.current);
      openWithSnapshot(snap, detail.message);
    });

    return () => {
      document.documentElement.classList.remove("cliphost-super-menu-overlay");
      unsubscribe();
    };
  }, [openWithSnapshot]);

  const openAt = useCallback(
    async (action = "window") => {
      if (!showDevToolbar) {
        return;
      }
      const snap = await createDevSession(action);
      openWithSnapshot(snap);
    },
    [createDevSession, openWithSnapshot, showDevToolbar]
  );

  const rebuild = useCallback(async () => {
    // Keep menu near current pointer when reopening from the debug toolbar.
    captureOverlayPointer(
      lastPointerRef.current.x,
      lastPointerRef.current.y
    );
    const snap = await createDevSession(String(session?.action ?? "window"));
    openWithSnapshot(snap);
  }, [captureOverlayPointer, createDevSession, openWithSnapshot, session?.action]);

  // Single top-level dismiss judge. Runs in the CAPTURE phase (top-down, before
  // any child), so no descendant stopPropagation can hide the press. A press is
  // "empty" when target.closest(INTERACTIVE_SELECTOR) is null — robust even when
  // a full-bleed filler child sits over blank space (unlike target===currentTarget).
  const onOverlayMouseDownCapture = useCallback(
    (e: MouseEvent<HTMLDivElement>) => {
      // Only judge while a session is open; when closed the dev launcher owns
      // empty-click-to-open (see onBackdropClick).
      if (!open) {
        return;
      }
      const target = e.target as HTMLElement | null;
      if (target && target.closest(INTERACTIVE_SELECTOR)) {
        return;
      }
      // Empty space: dismiss. Do NOT stopPropagation — SuperMenuTree relies on
      // document-level bubbling for its own outside handling. Host path posts
      // idle (hides the overlay window); dev path only collapses the React tree.
      e.preventDefault();
      dismissLocal(!showDevToolbar);
    },
    [dismissLocal, open, showDevToolbar]
  );

  const onBackdropClick = useCallback(
    (e: MouseEvent<HTMLDivElement>) => {
      if (e.target !== e.currentTarget) {
        return;
      }

      // Dev-only: click empty page to open the launcher menu. Host + open-state
      // dismiss is handled in onOverlayMouseDownCapture above.
      if (!showDevToolbar || open || busy) {
        return;
      }
      void openAt("window");
    },
    [busy, open, openAt, showDevToolbar]
  );

  return (
    <div
      className={[
        "super-menu-overlay-page",
        showDevToolbar ? "super-menu-overlay-page--dev" : "",
        open ? "super-menu-overlay-page--open" : ""
      ]
        .filter(Boolean)
        .join(" ")}
      onMouseDownCapture={onOverlayMouseDownCapture}
      onMouseDown={onBackdropClick}
    >
      {showDevToolbar ? (
        <div
          className="super-menu-dev-toolbar"
          onClick={(e) => e.stopPropagation()}
          onMouseDown={(e) => e.stopPropagation()}
        >
          <span className="super-menu-dev-toolbar__title">
            Super Hub Dev{USE_SUPER_MENU_MOCK ? " (mock)" : " (api)"}
          </span>
          <button
            type="button"
            className="super-menu-dev-toolbar__btn"
            disabled={busy}
            onClick={() => {
              void rebuild();
            }}
          >
            重新打开
          </button>
          <button
            type="button"
            className="super-menu-dev-toolbar__btn"
            onClick={() => dismissLocal(false)}
          >
            关闭
          </button>
          <span className="super-menu-dev-toolbar__status" title={status}>
            {status}
          </span>
        </div>
      ) : null}

      {showDevToolbar && !open ? (
        <div
          className="super-menu-dev-launcher"
          onClick={(e) => e.stopPropagation()}
          onMouseDown={(e) => e.stopPropagation()}
        >
          <div className="super-menu-dev-launcher__hint">选择要打开的菜单</div>
          <div className="super-menu-dev-launcher__row" role="group" aria-label="打开菜单">
            {DEV_LAUNCHERS.map((item) => (
              <button
                key={item.id}
                type="button"
                className="super-menu-dev-launcher__btn"
                disabled={busy || !item.action}
                title={item.action ? `打开${item.label}` : undefined}
                onClick={(e) => {
                  if (!item.action) {
                    return;
                  }
                  captureOverlayPointer(e.clientX, e.clientY);
                  void openAt(item.action);
                }}
              >
                <span className="super-menu-dev-launcher__icon" aria-hidden>
                  <IconControl file={item.icon} size={28} />
                </span>
                <span>{item.label}</span>
              </button>
            ))}
          </div>
        </div>
      ) : null}

      <div className="super-menu-overlay-root" aria-label="Super Hub">
        {open ? (
          <SuperHub
            seedSession={session}
            hostMenuAnchor={hostMenuAnchor}
            onDismiss={() => dismissLocal(!showDevToolbar)}
            onStatus={setStatus}
          />
        ) : null}
      </div>
    </div>
  );
}
