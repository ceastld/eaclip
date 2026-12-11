import { useCallback, useEffect, useLayoutEffect, useRef, useState, type JSX } from "react";
import { createPortal } from "react-dom";
import { useNativeHoverPopup } from "../core/nativeHoverPopup";

type SettingsFieldHelpHintProps = {
  label: string;
  description: string;
};

type TipLayout = {
  top: number;
  left: number;
  width: number;
  maxHeight: number;
  placement: "above" | "below";
};

const VIEWPORT_MARGIN_PX = 8;
const TRIGGER_GAP_PX = 6;
const TIP_MIN_WIDTH_PX = 10 * 16;
const TIP_MAX_WIDTH_PX = 320;

function computeTipLayout(trigger: DOMRect, tipWidth: number, tipHeight: number): TipLayout {
  const width = Math.min(
    Math.max(tipWidth, TIP_MIN_WIDTH_PX),
    window.innerWidth - VIEWPORT_MARGIN_PX * 2
  );

  const spaceAbove = trigger.top - VIEWPORT_MARGIN_PX - TRIGGER_GAP_PX;
  const spaceBelow = window.innerHeight - trigger.bottom - VIEWPORT_MARGIN_PX - TRIGGER_GAP_PX;
  const placement =
    spaceAbove >= tipHeight || spaceAbove >= spaceBelow ? "above" : "below";
  const maxHeight = Math.max(64, placement === "above" ? spaceAbove : spaceBelow);

  const clampedHeight = Math.min(tipHeight, maxHeight);
  let top =
    placement === "above"
      ? trigger.top - TRIGGER_GAP_PX - clampedHeight
      : trigger.bottom + TRIGGER_GAP_PX;

  top = Math.max(
    VIEWPORT_MARGIN_PX,
    Math.min(top, window.innerHeight - VIEWPORT_MARGIN_PX - clampedHeight)
  );

  let left = trigger.left + trigger.width / 2 - width / 2;
  left = Math.max(
    VIEWPORT_MARGIN_PX,
    Math.min(left, window.innerWidth - VIEWPORT_MARGIN_PX - width)
  );

  return { top, left, width, maxHeight, placement };
}

/**
 * Non-focus help affordance; description shown on hover via viewport-clamped floating tip.
 */
export function SettingsFieldHelpHint(props: SettingsFieldHelpHintProps): JSX.Element | null {
  const text = props.description.trim();
  const [open, setOpen] = useState(false);
  const [layout, setLayout] = useState<TipLayout | null>(null);
  const rootRef = useRef<HTMLSpanElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const tipRef = useRef<HTMLSpanElement>(null);
  const native = useNativeHoverPopup(open, triggerRef.current, text, undefined, false);

  const updateLayout = useCallback((): void => {
    const trigger = triggerRef.current;
    const tip = tipRef.current;
    if (!trigger || !tip) {
      return;
    }

    const triggerRect = trigger.getBoundingClientRect();
    const tipRect = tip.getBoundingClientRect();
    const width = Math.min(TIP_MAX_WIDTH_PX, window.innerWidth - VIEWPORT_MARGIN_PX * 2);
    setLayout(computeTipLayout(triggerRect, width, tipRect.height));
  }, []);

  useLayoutEffect(() => {
    if (!open) {
      return;
    }
    updateLayout();
  }, [open, text, updateLayout]);

  useEffect(() => {
    if (!open) {
      return undefined;
    }

    const onReposition = (): void => {
      updateLayout();
    };

    window.addEventListener("resize", onReposition);
    window.addEventListener("scroll", onReposition, true);
    return () => {
      window.removeEventListener("resize", onReposition);
      window.removeEventListener("scroll", onReposition, true);
    };
  }, [open, updateLayout]);

  if (!text) {
    return null;
  }

  const tipWidth = Math.min(TIP_MAX_WIDTH_PX, window.innerWidth - VIEWPORT_MARGIN_PX * 2);

  return (
    <span
      ref={rootRef}
      className="settings-field-help"
      onMouseEnter={() => setOpen(true)}
      onMouseLeave={() => {
        setOpen(false);
        setLayout(null);
      }}
    >
      <button
        ref={triggerRef}
        type="button"
        className="settings-field-help-trigger"
        aria-label={`${props.label}说明`}
        aria-describedby={open && layout ? "settings-field-help-floating-tip" : undefined}
        tabIndex={-1}
        onMouseDown={(event) => event.preventDefault()}
      >
        ?
      </button>
      {open && !native
        ? createPortal(
            <span
              ref={tipRef}
              id="settings-field-help-floating-tip"
              className={[
                "settings-field-help-tip",
                "settings-field-help-tip--floating",
                layout?.placement === "below" ? "settings-field-help-tip--below" : ""
              ]
                .filter(Boolean)
                .join(" ")}
              role="tooltip"
              style={
                layout
                  ? {
                      top: `${layout.top}px`,
                      left: `${layout.left}px`,
                      width: `${layout.width}px`,
                      maxHeight: `${layout.maxHeight}px`,
                      visibility: "visible"
                    }
                  : {
                      position: "fixed",
                      left: 0,
                      top: 0,
                      width: `${tipWidth}px`,
                      maxHeight: "240px",
                      visibility: "hidden"
                    }
              }
            >
              {text}
            </span>,
            document.body
          )
        : null}
    </span>
  );
}
