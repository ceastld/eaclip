import { useEffect, useLayoutEffect, type JSX, type RefObject } from "react";
import { createPortal } from "react-dom";
import type { ClipItemDto } from "../core/apiClient";

export type FifoPasteQueuePanelState = {
  x: number;
  y: number;
  items: ClipItemDto[];
  startIndex: number;
};

type FifoPasteQueuePanelProps = {
  panel: FifoPasteQueuePanelState | null;
  panelRef: RefObject<HTMLDivElement>;
  onDismiss: () => void;
  onSelectStart: (index: number) => void;
  onStart: () => void;
};

function previewText(item: ClipItemDto): string {
  const raw = (item.summary || item.displayText || item.title || "").replace(/\s+/g, " ").trim();
  if (!raw) {
    return "(空)";
  }
  return raw.length <= 48 ? raw : `${raw.slice(0, 48)}…`;
}

export function FifoPasteQueuePanel(props: FifoPasteQueuePanelProps): JSX.Element | null {
  const { panel, panelRef, onDismiss, onSelectStart, onStart } = props;

  useEffect(() => {
    if (!panel) {
      return;
    }

    const isInside = (target: EventTarget | null): boolean =>
      panelRef.current != null && target instanceof Node && panelRef.current.contains(target);

    const onPointerDown = (event: MouseEvent): void => {
      if (!isInside(event.target)) {
        onDismiss();
      }
    };
    const onEscape = (event: KeyboardEvent): void => {
      if (event.key === "Escape") {
        onDismiss();
      }
    };
    document.addEventListener("mousedown", onPointerDown, true);
    window.addEventListener("keydown", onEscape);
    window.addEventListener("blur", onDismiss);
    window.addEventListener("resize", onDismiss);
    return () => {
      document.removeEventListener("mousedown", onPointerDown, true);
      window.removeEventListener("keydown", onEscape);
      window.removeEventListener("blur", onDismiss);
      window.removeEventListener("resize", onDismiss);
    };
  }, [panel, panelRef, onDismiss]);

  useLayoutEffect(() => {
    const el = panelRef.current;
    if (!el || !panel) {
      return;
    }
    const vh = window.innerHeight;
    const vw = window.innerWidth;
    const rect = el.getBoundingClientRect();
    let top = panel.y;
    let left = panel.x;
    if (rect.bottom > vh - 8) {
      top = Math.max(8, vh - 8 - rect.height);
    }
    if (rect.right > vw - 8) {
      left = Math.max(8, vw - 8 - rect.width);
    }
    el.style.top = `${top}px`;
    el.style.left = `${left}px`;
  }, [panel, panelRef]);

  if (!panel) {
    return null;
  }

  const lastIndex = panel.items.length - 1;
  return createPortal(
    <div
      ref={panelRef}
      className="fifo-paste-queue-panel"
      data-clip-portal-overlay=""
      style={{ left: `${panel.x}px`, top: `${panel.y}px` }}
      role="dialog"
      aria-label="连续粘贴队列"
    >
      <div className="fifo-paste-queue-panel__title">连续粘贴（先进先出）</div>
      <div className="fifo-paste-queue-panel__hint">最早在上，点一行可裁掉更早的条目</div>
      <ul className="fifo-paste-queue-panel__list">
        {panel.items.map((item, index) => {
          const trimmed = index < panel.startIndex;
          const isEnd = index === lastIndex;
          return (
            <li key={item.id || String(index)}>
              <button
                type="button"
                className={[
                  "fifo-paste-queue-panel__row",
                  trimmed ? "fifo-paste-queue-panel__row--trimmed" : "",
                  index === panel.startIndex ? "fifo-paste-queue-panel__row--start" : "",
                  isEnd ? "fifo-paste-queue-panel__row--end" : ""
                ].filter(Boolean).join(" ")}
                onClick={() => onSelectStart(index)}
              >
                <span className="fifo-paste-queue-panel__index">{index + 1}</span>
                <span className="fifo-paste-queue-panel__text">{previewText(item)}</span>
                {isEnd ? <span className="fifo-paste-queue-panel__badge">终点</span> : null}
              </button>
            </li>
          );
        })}
      </ul>
      <div className="fifo-paste-queue-panel__actions">
        <button type="button" className="fifo-paste-queue-panel__btn primary" onClick={onStart}>
          开始
        </button>
        <button type="button" className="fifo-paste-queue-panel__btn" onClick={onDismiss}>
          取消
        </button>
      </div>
    </div>,
    document.body
  );
}
