import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import "./KeyboardPasteHintPreview.css";
import keyboardIconUrl from "../../../ui-design/assets/keyboard.svg?url";

export type KeyboardPasteStatusProps = {
  /** The preview owns this state; pinning alone does not enable number paste. */
  active: boolean;
  inactiveReason?: string;
  expandedHint?: boolean;
  hintKey?: string | number;
  onDismissHint?: () => void;
  className?: string;
};

const HINT_DURATION_MS = 4000;

function KeyboardIcon(): JSX.Element {
  return <span className="keyboard-paste-status__icon" aria-hidden="true"
    style={{ maskImage: `url("${keyboardIconUrl}")`, WebkitMaskImage: `url("${keyboardIconUrl}")` }} />;
}

/** A visual status only: no host, clipboard or keyboard input is connected. */
export function KeyboardPasteStatus({
  active,
  inactiveReason,
  expandedHint = false,
  hintKey,
  onDismissHint,
  className = ""
}: KeyboardPasteStatusProps): JSX.Element {
  const bubbleId = useId();
  const anchorRef = useRef<HTMLSpanElement>(null);
  const bubbleRef = useRef<HTMLDivElement>(null);
  const remainingRef = useRef(HINT_DURATION_MS);
  const pointerInsideRef = useRef(false);
  const lifecycleRef = useRef({ active, hintKey, automaticSeen: active && expandedHint, epoch: 0 });
  const onDismissRef = useRef(onDismissHint);
  onDismissRef.current = onDismissHint;
  const [hintOpen, setHintOpen] = useState(active && expandedHint);
  const [hovered, setHovered] = useState(false);
  const [focused, setFocused] = useState(false);
  const [suppressed, setSuppressed] = useState(false);
  const [presentationActive, setPresentationActive] = useState(active);
  const firstHint = active && expandedHint && hintOpen;
  const visible = presentationActive === active && !suppressed && (firstHint || hovered || focused);

  useLayoutEffect(() => {
    const lifecycle = lifecycleRef.current;
    const stateChanged = lifecycle.active !== active;
    const replay = lifecycle.hintKey !== hintKey;
    if (replay) {
      lifecycle.hintKey = hintKey;
      lifecycle.automaticSeen = false;
    }
    if (stateChanged || replay) {
      lifecycle.active = active;
      lifecycle.epoch += 1;
      pointerInsideRef.current = false;
      setPresentationActive(active);
      setHintOpen(false);
      setHovered(false);
      setFocused(false);
      setSuppressed(true);
      if (stateChanged && hintOpen) onDismissRef.current?.();
    }
    // A state change never replays an already seen first notice. The explicit
    // fixture replay key starts a new baseline; the first valid state may open
    // its one automatic notice if no valid notice has appeared yet.
    if (active && expandedHint && !lifecycle.automaticSeen) {
      lifecycle.automaticSeen = true;
      remainingRef.current = HINT_DURATION_MS;
      setHintOpen(true);
      setSuppressed(false);
    } else if (!expandedHint) {
      setHintOpen(false);
    }
  }, [active, expandedHint, hintKey]);

  useEffect(() => {
    if (!firstHint || hovered || focused || suppressed) return;
    const epoch = lifecycleRef.current.epoch;
    const remaining = remainingRef.current;
    const started = performance.now();
    const timeout = window.setTimeout(() => {
      if (lifecycleRef.current.epoch !== epoch) return;
      setHintOpen(false);
      setSuppressed(true);
      onDismissRef.current?.();
    }, remaining);
    return () => {
      window.clearTimeout(timeout);
      if (lifecycleRef.current.epoch === epoch) {
        remainingRef.current = Math.max(0, remaining - (performance.now() - started));
      }
    };
  }, [firstHint, hovered, focused, suppressed, hintKey]);

  useEffect(() => {
    if (!visible || firstHint) return;
    // Manual help is bounded even while the same pointer/focus remains here.
    // Moving between the marker and bubble does not restart this deadline.
    const epoch = lifecycleRef.current.epoch;
    const timeout = window.setTimeout(() => {
      if (lifecycleRef.current.epoch !== epoch) return;
      setSuppressed(true);
      setFocused(false);
      onDismissRef.current?.();
    }, HINT_DURATION_MS);
    return () => window.clearTimeout(timeout);
  }, [visible, firstHint, hintKey]);

  useLayoutEffect(() => {
    const anchor = anchorRef.current;
    const bubble = bubbleRef.current;
    if (!anchor || !bubble || !visible) return;
    // A top-layer popover keeps the surrounding theme variables while escaping
    // the stage's overflow, including a preview folded to only its caption.
    bubble.setAttribute("popover", "manual");
    const supportsPopover = typeof bubble.showPopover === "function";
    if (supportsPopover) bubble.showPopover();
    const viewport = anchor.ownerDocument.defaultView;
    if (!viewport) return;
    const boundary = anchor.closest<HTMLElement>(
      "[data-keyboard-hint-boundary], .next-titlebar, .gpui-align-titlebar"
    );
    const updatePosition = () => {
      const rect = anchor.getBoundingClientRect();
      const frame = boundary?.getBoundingClientRect();
      const minLeft = Math.max(8, (frame?.left ?? 0) + 8);
      const maxRight = Math.min(viewport.innerWidth - 8, (frame?.right ?? viewport.innerWidth) - 8);
      const width = Math.max(0, Math.min(240, maxRight - minLeft));
      const left = Math.max(minLeft, Math.min(rect.right - width, maxRight - width));
      bubble.style.width = `${width}px`;
      bubble.style.left = `${left}px`;
      const height = bubble.getBoundingClientRect().height;
      const below = rect.bottom + 8;
      const above = below + height > viewport.innerHeight - 8 && rect.top - height - 8 >= 8;
      bubble.style.top = `${above ? rect.top - height - 8 : below}px`;
      bubble.dataset.placement = above ? "above" : "below";
      bubble.style.setProperty("--keyboard-hint-arrow", `${Math.max(12, Math.min(rect.left + rect.width / 2 - left, width - 12))}px`);
    };
    updatePosition();
    const observer = new ResizeObserver(updatePosition);
    observer.observe(anchor);
    if (boundary) observer.observe(boundary);
    const scrollContainer = anchor.closest(".gpui-align-page");
    scrollContainer?.addEventListener("scroll", updatePosition, { passive: true });
    viewport.addEventListener("resize", updatePosition);
    return () => {
      observer.disconnect();
      scrollContainer?.removeEventListener("scroll", updatePosition);
      viewport.removeEventListener("resize", updatePosition);
      if (supportsPopover && bubble.matches(":popover-open")) bubble.hidePopover();
    };
  }, [visible, active, firstHint, inactiveReason]);

  const dismissHint = () => {
    lifecycleRef.current.epoch += 1;
    setHintOpen(false);
    setSuppressed(true);
    setFocused(false);
    onDismissRef.current?.();
  };

  const containsHelp = (target: EventTarget | null) => target instanceof Node
    && (anchorRef.current?.contains(target) || bubbleRef.current?.contains(target));

  return <span ref={anchorRef}
    className={`keyboard-paste-status${active ? " is-active" : ""}${className ? ` ${className}` : ""}`}
    data-active={active}
    onPointerEnter={(event) => {
      if (pointerInsideRef.current || (suppressed && bubbleRef.current?.contains(event.target as Node))) return;
      pointerInsideRef.current = true;
      setHovered(true);
      setSuppressed(false);
    }}
    onPointerLeave={(event) => {
      if (containsHelp(event.relatedTarget)) return;
      pointerInsideRef.current = false;
      setHovered(false);
    }}
    onPointerCancel={() => {
      pointerInsideRef.current = false;
      setHovered(false);
      setFocused(false);
      setSuppressed(true);
    }}
    onFocusCapture={(event) => {
      if (!(event.target instanceof HTMLElement) || !event.target.matches(":focus-visible")) return;
      setFocused(true);
      if (!containsHelp(event.relatedTarget)) setSuppressed(false);
    }}
    onBlurCapture={(event) => {
      if (!containsHelp(event.relatedTarget)) setFocused(false);
    }}
    onPointerDown={(event) => {
      setFocused(false);
      event.stopPropagation();
    }}>
    <button type="button" className="keyboard-paste-status__trigger"
      aria-label={active ? "数字键粘贴中" : "数字键粘贴已暂停"}
      aria-describedby={visible ? bubbleId : undefined}>
      <KeyboardIcon />
      <span className="keyboard-paste-status__dot" aria-hidden="true" />
    </button>
    <div ref={bubbleRef} id={bubbleId} className="keyboard-paste-status__bubble"
      data-visible={visible} data-first-hint={firstHint}
      role={firstHint ? "note" : "tooltip"} aria-hidden={!visible}>
      <div className="keyboard-paste-status__heading">
        <span className="keyboard-paste-status__heading-icon"><KeyboardIcon /></span>
        <strong>{active ? "数字键粘贴中" : "数字粘贴已暂停"}</strong>
        <button type="button" className="keyboard-paste-status__close"
          aria-label="关闭数字粘贴提示" onClick={dismissHint}>
          <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true"><path d="m3 3 6 6M9 3 3 9" /></svg>
        </button>
      </div>
      {active ? <>
        <p><kbd>1–9</kbd><span className="keyboard-paste-status__key-separator">、</span><kbd>0</kbd> 粘贴对应条目。</p>
        <p>可在其它窗口选择输入位置。</p>
        <p>在外部开始打字后，自动恢复正常输入。</p>
        <div className="keyboard-paste-status__exit">按 <kbd>Esc</kbd> 隐藏剪贴板，恢复正常输入。</div>
      </> : <p className="keyboard-paste-status__reason">{inactiveReason ?? "当前未接管数字键，数字输入仍交给正在使用的窗口。"}</p>}
    </div>
  </span>;
}
