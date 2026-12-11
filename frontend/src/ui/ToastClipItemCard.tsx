import { useCallback, useRef } from "react";
import type { ClipItemDto } from "../core/apiClient";
import { getClipKindDisplayLabel } from "../core/clipKindUi";
import { ClipListItemPreviewRow } from "./ClipListItemPreviewRow";
import { CopyToastClipActions } from "./CopyToastClipActions";

export type ToastClipItemCardProps = {
  toastId: string;
  kindClass: string;
  clipItem: ClipItemDto;
  isClipPreviewOnly: boolean;
  phaseClass: string;
  paused: boolean;
  durationMs: number;
  iconSlot: JSX.Element | null;
  title?: string;
  message?: string;
  onDismiss: (id: string) => void;
  onPauseHover: (id: string) => void;
  onContextMenuOpenChange: (id: string, open: boolean) => void;
  onEnterAnimationEnd: (id: string) => void;
  onExitAnimationEnd?: (id: string) => void;
  onSetHovered: (id: string | null) => void;
};

/** Bottom-center copy toast card with interactive actions / context menu / double-click edit. */
export function ToastClipItemCard(props: ToastClipItemCardProps): JSX.Element {
  const {
    toastId,
    kindClass,
    clipItem,
    isClipPreviewOnly,
    phaseClass,
    paused,
    durationMs,
    iconSlot,
    title,
    message,
    onDismiss,
    onPauseHover,
    onContextMenuOpenChange,
    onEnterAnimationEnd,
    onExitAnimationEnd,
    onSetHovered
  } = props;

  const chromeHandlersRef = useRef<{
    openContextMenu: (event: React.MouseEvent<HTMLElement>) => void;
    openEdit: () => void;
  } | null>(null);

  const bindChromeHandlers = useCallback(
    (handlers: {
      openContextMenu: (event: React.MouseEvent<HTMLElement>) => void;
      openEdit: () => void;
    }) => {
      chromeHandlersRef.current = handlers;
    },
    []
  );

  const clipPreviewAriaLabel = [
    getClipKindDisplayLabel(clipItem.kind),
    clipItem.displayText?.trim() || clipItem.summary?.trim() || clipItem.title?.trim()
  ]
    .filter(Boolean)
    .join("：");

  return (
    <article
      data-toast-id={toastId}
      className={[
        "cliphost-toast",
        kindClass,
        "cliphost-toast--bottom",
        "cliphost-toast--from-host",
        "cliphost-toast--has-clip-item",
        "cliphost-toast--interactive",
        isClipPreviewOnly ? "cliphost-toast--clip-preview-only" : "",
        phaseClass,
        paused ? "cliphost-toast--paused" : ""
      ]
        .filter(Boolean)
        .join(" ")}
      role="status"
      aria-label={isClipPreviewOnly ? clipPreviewAriaLabel : undefined}
      title="双击编辑 · 右键更多操作"
      onAnimationEnd={(event) => {
        if (event.currentTarget !== event.target) {
          return;
        }
        if (event.animationName === "cliphost-toast-bottom-enter") {
          onEnterAnimationEnd(toastId);
        }
        if (
          event.animationName === "cliphost-toast-bottom-exit" &&
          phaseClass.includes("cliphost-toast--exit") &&
          onExitAnimationEnd
        ) {
          onExitAnimationEnd(toastId);
        }
      }}
      onPointerEnter={() => {
        onSetHovered(toastId);
        onPauseHover(toastId);
      }}
      onFocus={() => {
        onSetHovered(toastId);
        onPauseHover(toastId);
      }}
      onContextMenu={(event) => {
        chromeHandlersRef.current?.openContextMenu(event);
      }}
      onDoubleClick={(event) => {
        if ((event.target as HTMLElement | null)?.closest("button, a, input, textarea")) {
          return;
        }
        chromeHandlersRef.current?.openEdit();
      }}
    >
      {!isClipPreviewOnly ? <div className="cliphost-toast__glow" aria-hidden="true" /> : null}
      {iconSlot}
      <div className="cliphost-toast__content">
        {title ? <div className="cliphost-toast__title">{title}</div> : null}
        <ClipListItemPreviewRow item={clipItem} hideTitle eagerImage />
        {message ? <div className="cliphost-toast__message">{message}</div> : null}
        <CopyToastClipActions
          item={clipItem}
          onConsumed={() => onDismiss(toastId)}
          onContextMenuOpenChange={(open) => onContextMenuOpenChange(toastId, open)}
          isExiting={phaseClass.includes("cliphost-toast--exit")}
          onBindChromeHandlers={bindChromeHandlers}
        />
      </div>
      <button
        type="button"
        className="cliphost-toast__dismiss"
        aria-label="关闭"
        onClick={() => onDismiss(toastId)}
      >
        <svg viewBox="0 0 20 20" aria-hidden="true">
          <path
            fill="currentColor"
            d="M6.28 5.22a.75.75 0 0 0-1.06 1.06L8.94 10l-3.72 3.72a.75.75 0 1 0 1.06 1.06L10 11.06l3.72 3.72a.75.75 0 1 0 1.06-1.06L11.06 10l3.72-3.72a.75.75 0 0 0-1.06-1.06L10 8.94 6.28 5.22Z"
          />
        </svg>
      </button>
      {durationMs > 0 ? (
        <div
          className="cliphost-toast__progress"
          style={{ animationDuration: `${durationMs}ms` }}
          aria-hidden="true"
        />
      ) : null}
    </article>
  );
}
