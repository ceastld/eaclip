import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
  type ReactNode
} from "react";
import {
  centerDevPreviewWindowGeometry,
  clampDevPreviewWindowGeometry,
  DEV_PREVIEW_WINDOW_DEFAULT_GEOMETRY,
  DEV_PREVIEW_WINDOW_RESIZE_DIRECTIONS,
  readDevPreviewWindowGeometryFromSession,
  resizeDevPreviewWindowGeometry,
  writeDevPreviewWindowGeometryToSession,
  type DevPreviewWindowGeometry,
  type DevPreviewWindowResizeDirection
} from "../core/devPreviewWindowGeometry";
import {
  CLIP_HOST_TITLE_BAR_HEIGHT_PX,
  CLIP_HOST_WINDOW_TOP_SAFE_PX
} from "../core/clipHostTitleBarTypes";
import { subscribeClipHostWindowState } from "../core/clipHostWindowBridge";

type DevPreviewSimulatedWindowContextValue = {
  beginDragMove: (clientX: number, clientY: number, pointerId: number) => void;
};

const DevPreviewSimulatedWindowContext = createContext<DevPreviewSimulatedWindowContextValue | null>(
  null
);

export function useDevPreviewSimulatedWindowDrag(): DevPreviewSimulatedWindowContextValue["beginDragMove"] | null {
  return useContext(DevPreviewSimulatedWindowContext)?.beginDragMove ?? null;
}

type DragSession =
  | {
      kind: "move";
      pointerId: number;
      startClientX: number;
      startClientY: number;
      origin: DevPreviewWindowGeometry;
    }
  | {
      kind: "resize";
      pointerId: number;
      direction: DevPreviewWindowResizeDirection;
      startClientX: number;
      startClientY: number;
      origin: DevPreviewWindowGeometry;
    };

type DevPreviewSimulatedWindowProps = {
  children: ReactNode;
  "aria-label"?: string;
};

function getFrameSize(container: HTMLElement | null): { width: number; height: number } {
  if (!container) {
    return { width: 0, height: 0 };
  }

  return {
    width: container.clientWidth,
    height: container.clientHeight
  };
}

export function DevPreviewSimulatedWindow({
  children,
  "aria-label": ariaLabel
}: DevPreviewSimulatedWindowProps): JSX.Element {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const dragSessionRef = useRef<DragSession | null>(null);
  const usedStoredGeometryRef = useRef(readDevPreviewWindowGeometryFromSession() != null);
  const centeredRef = useRef(false);
  const [geometry, setGeometry] = useState<DevPreviewWindowGeometry>(() => {
    return readDevPreviewWindowGeometryFromSession() ?? DEV_PREVIEW_WINDOW_DEFAULT_GEOMETRY;
  });
  const [dragging, setDragging] = useState(false);
  const [collapsed, setCollapsed] = useState(false);

  useEffect(() => {
    return subscribeClipHostWindowState((detail) => {
      setCollapsed(detail.isCollapsed === true);
    });
  }, []);

  const applyGeometryWithinFrame = useCallback((next: DevPreviewWindowGeometry): DevPreviewWindowGeometry => {
    const frame = getFrameSize(containerRef.current);
    if (frame.width <= 0 || frame.height <= 0) {
      return next;
    }
    return clampDevPreviewWindowGeometry(next, frame.width, frame.height);
  }, []);

  useLayoutEffect(() => {
    if (usedStoredGeometryRef.current || centeredRef.current) {
      return;
    }

    const container = containerRef.current;
    if (!container) {
      return;
    }

    const frame = getFrameSize(container);
    if (frame.width <= 0 || frame.height <= 0) {
      return;
    }

    centeredRef.current = true;
    setGeometry((current) => centerDevPreviewWindowGeometry(current, frame.width, frame.height));
  }, []);

  useEffect(() => {
    const container = containerRef.current;
    if (!container || typeof ResizeObserver === "undefined") {
      return;
    }

    const observer = new ResizeObserver(() => {
      setGeometry((current) => applyGeometryWithinFrame(current));
    });
    observer.observe(container);
    return () => observer.disconnect();
  }, [applyGeometryWithinFrame]);

  useEffect(() => {
    writeDevPreviewWindowGeometryToSession(geometry);
  }, [geometry]);

  useEffect(() => {
    document.body.classList.toggle("app-dev-preview-window-dragging", dragging);
    return () => {
      document.body.classList.remove("app-dev-preview-window-dragging");
    };
  }, [dragging]);

  const finishDragSession = useCallback(() => {
    dragSessionRef.current = null;
    setDragging(false);
  }, []);

  const onWindowPointerMove = useCallback(
    (ev: PointerEvent) => {
      const session = dragSessionRef.current;
      if (!session || session.pointerId !== ev.pointerId) {
        return;
      }

      const frame = getFrameSize(containerRef.current);
      if (frame.width <= 0 || frame.height <= 0) {
        return;
      }

      const deltaX = ev.clientX - session.startClientX;
      const deltaY = ev.clientY - session.startClientY;

      if (session.kind === "move") {
        const next = clampDevPreviewWindowGeometry(
          {
            ...session.origin,
            x: session.origin.x + deltaX,
            y: session.origin.y + deltaY
          },
          frame.width,
          frame.height
        );
        setGeometry(next);
        return;
      }

      setGeometry(
        resizeDevPreviewWindowGeometry(
          session.origin,
          session.direction,
          deltaX,
          deltaY,
          frame.width,
          frame.height
        )
      );
    },
    []
  );

  useEffect(() => {
    if (!dragging) {
      return;
    }

    window.addEventListener("pointermove", onWindowPointerMove);
    window.addEventListener("pointerup", finishDragSession);
    window.addEventListener("pointercancel", finishDragSession);
    return () => {
      window.removeEventListener("pointermove", onWindowPointerMove);
      window.removeEventListener("pointerup", finishDragSession);
      window.removeEventListener("pointercancel", finishDragSession);
    };
  }, [dragging, finishDragSession, onWindowPointerMove]);

  const beginDragMove = useCallback(
    (clientX: number, clientY: number, pointerId: number) => {
      dragSessionRef.current = {
        kind: "move",
        pointerId,
        startClientX: clientX,
        startClientY: clientY,
        origin: geometry
      };
      setDragging(true);
    },
    [geometry]
  );

  const beginResize = useCallback(
    (direction: DevPreviewWindowResizeDirection, ev: ReactPointerEvent<HTMLDivElement>) => {
      if (ev.button !== 0) {
        return;
      }

      ev.preventDefault();
      ev.stopPropagation();
      dragSessionRef.current = {
        kind: "resize",
        pointerId: ev.pointerId,
        direction,
        startClientX: ev.clientX,
        startClientY: ev.clientY,
        origin: geometry
      };
      setDragging(true);
      ev.currentTarget.setPointerCapture(ev.pointerId);
    },
    [geometry]
  );

  return (
    <DevPreviewSimulatedWindowContext.Provider value={{ beginDragMove }}>
      <div ref={containerRef} className="app-dev-preview-window-stage">
        <div
          className={[
            "app-dev-preview-window",
            "app-dev-preview-window--clipboard",
            "app-dev-preview-window--interactive",
            collapsed ? "is-collapsed" : ""
          ]
            .filter(Boolean)
            .join(" ")}
          aria-label={ariaLabel}
          style={{
            left: geometry.x,
            top: geometry.y,
            width: geometry.width,
            height: collapsed
              ? CLIP_HOST_TITLE_BAR_HEIGHT_PX + CLIP_HOST_WINDOW_TOP_SAFE_PX + 2
              : geometry.height
          }}
        >
          {children}
          <div className="app-dev-preview-window-handles" aria-hidden>
            {DEV_PREVIEW_WINDOW_RESIZE_DIRECTIONS.map((direction) => (
              <div
                key={direction}
                className={`app-dev-preview-window-handle app-dev-preview-window-handle--${direction}`}
                onPointerDown={(ev) => beginResize(direction, ev)}
              />
            ))}
          </div>
        </div>
      </div>
    </DevPreviewSimulatedWindowContext.Provider>
  );
}
