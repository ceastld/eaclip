import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { JSX } from "react";
import { createPortal } from "react-dom";

export type SettingsEnumOption = {
  key: string;
  name: string;
  des: string;
};

type MenuLayout = {
  top: number;
  left: number;
  width: number;
  maxHeight: number;
  placement: "below" | "above";
};

const MENU_GAP_PX = 4;
const VIEWPORT_MARGIN_PX = 8;

function computeMenuLayout(trigger: HTMLElement, menuHeightEstimate: number): MenuLayout {
  const rect = trigger.getBoundingClientRect();
  const width = Math.max(rect.width, 168);
  const left = Math.min(
    Math.max(VIEWPORT_MARGIN_PX, rect.right - width),
    window.innerWidth - VIEWPORT_MARGIN_PX - width
  );

  const spaceBelow = window.innerHeight - rect.bottom - MENU_GAP_PX - VIEWPORT_MARGIN_PX;
  const spaceAbove = rect.top - MENU_GAP_PX - VIEWPORT_MARGIN_PX;
  const placement = spaceBelow >= Math.min(menuHeightEstimate, 160) || spaceBelow >= spaceAbove ? "below" : "above";

  const maxHeight =
    placement === "below"
      ? Math.max(120, spaceBelow)
      : Math.max(120, spaceAbove);

  const top =
    placement === "below"
      ? rect.bottom + MENU_GAP_PX
      : Math.max(VIEWPORT_MARGIN_PX, rect.top - MENU_GAP_PX - Math.min(menuHeightEstimate, maxHeight));

  return { top, left, width, maxHeight, placement };
}

type SettingsEnumPickerProps = {
  value: string;
  options: readonly SettingsEnumOption[];
  onChange: (value: string) => void;
  ariaLabel: string;
  stretchClass: string;
  disabled?: boolean;
};

export function SettingsEnumPicker(props: SettingsEnumPickerProps): JSX.Element {
  const { value, options, onChange, ariaLabel, stretchClass, disabled = false } = props;
  const [open, setOpen] = useState(false);
  const [menuLayout, setMenuLayout] = useState<MenuLayout | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);

  const selected = options.find((opt) => opt.key === value);
  const displayLabel = selected?.name ?? (value || "—");

  const closeMenu = useCallback((): void => {
    setOpen(false);
  }, []);

  const updateMenuLayout = useCallback((): void => {
    const trigger = triggerRef.current;
    if (!trigger) {
      return;
    }
    const estimate = Math.min(options.length * 36 + 8, 240);
    setMenuLayout(computeMenuLayout(trigger, estimate));
  }, [options.length]);

  useLayoutEffect(() => {
    if (!open) {
      return;
    }
    updateMenuLayout();
  }, [open, updateMenuLayout, options, value]);

  useEffect(() => {
    if (!open) {
      return undefined;
    }

    const onPointerDown = (event: PointerEvent): void => {
      const target = event.target as Node;
      if (rootRef.current?.contains(target) || menuRef.current?.contains(target)) {
        return;
      }
      closeMenu();
    };

    const onKeyDown = (event: KeyboardEvent): void => {
      if (event.key === "Escape") {
        event.preventDefault();
        closeMenu();
      }
    };

    const onReposition = (): void => {
      updateMenuLayout();
    };

    document.addEventListener("pointerdown", onPointerDown, true);
    document.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("resize", onReposition);
    window.addEventListener("scroll", onReposition, true);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
      document.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("resize", onReposition);
      window.removeEventListener("scroll", onReposition, true);
    };
  }, [closeMenu, open, updateMenuLayout]);

  const toggleMenu = useCallback((): void => {
    if (disabled) {
      return;
    }
    setOpen((prev) => !prev);
  }, [disabled]);

  const pickOption = useCallback(
    (next: string): void => {
      onChange(next);
      closeMenu();
    },
    [closeMenu, onChange]
  );

  const stretch = stretchClass === "settings-control-stretch";

  return (
    <div
      ref={rootRef}
      className={["settings-enum-picker", stretch ? "settings-enum-picker--stretch" : ""]
        .filter(Boolean)
        .join(" ")}
    >
      <button
        ref={triggerRef}
        type="button"
        className="settings-enum-picker-trigger"
        aria-label={ariaLabel}
        aria-haspopup="listbox"
        aria-expanded={open}
        disabled={disabled}
        onMouseDown={(event) => {
          event.preventDefault();
          toggleMenu();
        }}
      >
        <span className="settings-enum-picker-label">{displayLabel}</span>
        <span className="settings-enum-picker-chevron" aria-hidden="true" />
      </button>

      {open && menuLayout
        ? createPortal(
            <div
              ref={menuRef}
              className={[
                "settings-enum-picker-menu",
                menuLayout.placement === "above" ? "settings-enum-picker-menu--above" : ""
              ]
                .filter(Boolean)
                .join(" ")}
              role="listbox"
              aria-label={ariaLabel}
              style={{
                top: `${menuLayout.top}px`,
                left: `${menuLayout.left}px`,
                width: `${menuLayout.width}px`,
                maxHeight: `${menuLayout.maxHeight}px`
              }}
            >
              {options.map((opt) => {
                const selectedOption = opt.key === value;
                return (
                  <button
                    key={opt.key}
                    type="button"
                    role="option"
                    aria-selected={selectedOption}
                    title={opt.des || undefined}
                    className={["settings-enum-picker-option", selectedOption ? "is-selected" : ""]
                      .filter(Boolean)
                      .join(" ")}
                    onMouseDown={(event) => event.preventDefault()}
                    onClick={() => pickOption(opt.key)}
                  >
                    <span className="settings-enum-picker-option-label">{opt.name}</span>
                    {opt.des ? (
                      <span className="settings-enum-picker-option-desc">{opt.des}</span>
                    ) : null}
                  </button>
                );
              })}
            </div>,
            document.body
          )
        : null}
    </div>
  );
}
