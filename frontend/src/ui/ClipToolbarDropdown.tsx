import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { JSX, Ref } from "react";
import { createPortal } from "react-dom";

export type ClipToolbarDropdownOption<T extends string | number> = {
  value: T;
  label: string;
  description?: string;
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
  const width = Math.max(rect.width, 220);
  const left = Math.min(
    Math.max(VIEWPORT_MARGIN_PX, rect.left),
    window.innerWidth - VIEWPORT_MARGIN_PX - width
  );

  const spaceBelow = window.innerHeight - rect.bottom - MENU_GAP_PX - VIEWPORT_MARGIN_PX;
  const spaceAbove = rect.top - MENU_GAP_PX - VIEWPORT_MARGIN_PX;
  const placement = spaceBelow >= Math.min(menuHeightEstimate, 160) || spaceBelow >= spaceAbove ? "below" : "above";

  const maxHeight = placement === "below" ? Math.max(120, spaceBelow) : Math.max(120, spaceAbove);
  const top =
    placement === "below"
      ? rect.bottom + MENU_GAP_PX
      : Math.max(VIEWPORT_MARGIN_PX, rect.top - MENU_GAP_PX - Math.min(menuHeightEstimate, maxHeight));

  return { top, left, width, maxHeight, placement };
}

type ClipToolbarDropdownProps<T extends string | number> = {
  id?: string;
  value: T;
  options: readonly ClipToolbarDropdownOption<T>[];
  onChange: (value: T) => void;
  ariaLabel?: string;
  ariaLabelledBy?: string;
  stretch?: boolean;
  disabled?: boolean;
};

export function ClipToolbarDropdown<T extends string | number>(
  props: ClipToolbarDropdownProps<T>
): JSX.Element {
  const {
    id,
    value,
    options,
    onChange,
    ariaLabel,
    ariaLabelledBy,
    stretch = false,
    disabled = false
  } = props;

  const [open, setOpen] = useState(false);
  const [menuLayout, setMenuLayout] = useState<MenuLayout | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);

  const selected = options.find((opt) => opt.value === value);
  const displayLabel = selected?.label ?? String(value);

  const closeMenu = useCallback((): void => {
    setOpen(false);
  }, []);

  const updateMenuLayout = useCallback((): void => {
    const trigger = triggerRef.current;
    if (!trigger) {
      return;
    }
    const estimate = Math.min(options.length * 44 + 8, 260);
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
    (next: T): void => {
      onChange(next);
      closeMenu();
    },
    [closeMenu, onChange]
  );

  let triggerTitle: string | undefined;
  if (selected?.description) {
    triggerTitle = `${selected.label} — ${selected.description}`;
  } else if (selected?.label) {
    triggerTitle = selected.label;
  }

  return (
    <div
      ref={rootRef}
      className={["clip-toolbar-dropdown", stretch ? "clip-toolbar-dropdown--stretch" : ""]
        .filter(Boolean)
        .join(" ")}
    >
      <button
        ref={triggerRef}
        id={id}
        type="button"
        className="clip-toolbar-dropdown-trigger"
        aria-label={ariaLabel}
        aria-labelledby={ariaLabelledBy}
        aria-haspopup="listbox"
        aria-expanded={open}
        title={triggerTitle}
        disabled={disabled}
        onMouseDown={(event) => {
          event.preventDefault();
          toggleMenu();
        }}
      >
        <span className="clip-toolbar-dropdown-label">{displayLabel}</span>
        <span className="clip-toolbar-dropdown-chevron" aria-hidden="true" />
      </button>

      {open && menuLayout
        ? createPortal(
            <DropdownMenu
              menuRef={menuRef}
              menuLayout={menuLayout}
              ariaLabel={ariaLabel ?? ariaLabelledBy}
              options={options}
              value={value}
              onPick={pickOption}
            />,
            document.body
          )
        : null}
    </div>
  );
}

type DropdownMenuProps<T extends string | number> = {
  menuRef: Ref<HTMLDivElement>;
  menuLayout: MenuLayout;
  ariaLabel?: string;
  options: readonly ClipToolbarDropdownOption<T>[];
  value: T;
  onPick: (value: T) => void;
};

function DropdownMenu<T extends string | number>(props: DropdownMenuProps<T>): JSX.Element {
  const { menuRef, menuLayout, ariaLabel, options, value, onPick } = props;

  return (
    <div
      ref={menuRef}
      className={[
        "clip-toolbar-dropdown-menu",
        menuLayout.placement === "above" ? "clip-toolbar-dropdown-menu--above" : ""
      ]
        .filter(Boolean)
        .join(" ")}
      role="listbox"
      aria-label={ariaLabel}
      data-clip-portal-overlay=""
      style={{
        top: `${menuLayout.top}px`,
        left: `${menuLayout.left}px`,
        width: `${menuLayout.width}px`,
        maxHeight: `${menuLayout.maxHeight}px`
      }}
    >
      {options.map((opt) => {
        const selectedOption = opt.value === value;
        return (
          <button
            key={String(opt.value)}
            type="button"
            role="option"
            aria-selected={selectedOption}
            title={opt.description}
            className={["clip-toolbar-dropdown-option", selectedOption ? "is-selected" : ""]
              .filter(Boolean)
              .join(" ")}
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => onPick(opt.value)}
          >
            <span className="clip-toolbar-dropdown-option-label">{opt.label}</span>
            {opt.description ? (
              <span className="clip-toolbar-dropdown-option-desc">{opt.description}</span>
            ) : null}
          </button>
        );
      })}
    </div>
  );
}
