import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { JSX, Ref } from "react";
import { createPortal } from "react-dom";
import {
  FAVOR_FOLDER_PICKER_HOME_ID,
  type FavorFolderPickerRow
} from "../core/favorFolderPickerUtils";

export type { FavorFolderPickerRow };
export { FAVOR_FOLDER_PICKER_HOME_ID };

type MenuLayout = {
  top: number;
  left: number;
  width: number;
  maxHeight: number;
  placement: "below" | "above";
};

const MENU_GAP_PX = 4;
const VIEWPORT_MARGIN_PX = 8;
const DEPTH_INDENT_PX = 12;

function computeMenuLayout(trigger: HTMLElement, menuHeightEstimate: number): MenuLayout {
  const rect = trigger.getBoundingClientRect();
  const width = Math.max(rect.width, 220);
  const left = Math.min(
    Math.max(VIEWPORT_MARGIN_PX, rect.left),
    window.innerWidth - VIEWPORT_MARGIN_PX - width
  );

  const spaceBelow = window.innerHeight - rect.bottom - MENU_GAP_PX - VIEWPORT_MARGIN_PX;
  const spaceAbove = rect.top - MENU_GAP_PX - VIEWPORT_MARGIN_PX;
  const placement =
    spaceBelow >= Math.min(menuHeightEstimate, 160) || spaceBelow >= spaceAbove ? "below" : "above";

  const maxHeight = placement === "below" ? Math.max(120, spaceBelow) : Math.max(120, spaceAbove);
  const top =
    placement === "below"
      ? rect.bottom + MENU_GAP_PX
      : Math.max(VIEWPORT_MARGIN_PX, rect.top - MENU_GAP_PX - Math.min(menuHeightEstimate, maxHeight));

  return { top, left, width, maxHeight, placement };
}

export type FavorFolderPickerPopupProps = {
  rows: FavorFolderPickerRow[];
  /** Selected id; "" / FAVOR_FOLDER_PICKER_HOME_ID = home / uncategorized. */
  value: string;
  onSelect: (row: FavorFolderPickerRow) => void;
  ariaLabel?: string;
  disabled?: boolean;
  className?: string;
  stretch?: boolean;
};

export function FavorFolderPickerPopup(props: FavorFolderPickerPopupProps): JSX.Element {
  const {
    rows,
    value,
    onSelect,
    ariaLabel = "选择收藏夹",
    disabled = false,
    className,
    stretch = false
  } = props;

  const [open, setOpen] = useState(false);
  const [menuLayout, setMenuLayout] = useState<MenuLayout | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);

  const selectedRow = useMemo((): FavorFolderPickerRow | undefined => {
    const normalized = value || FAVOR_FOLDER_PICKER_HOME_ID;
    return rows.find((row) => (row.id || FAVOR_FOLDER_PICKER_HOME_ID) === normalized);
  }, [rows, value]);

  const displayTitle = selectedRow?.title ?? "选择收藏夹";

  const closeMenu = useCallback((): void => {
    setOpen(false);
  }, []);

  const updateMenuLayout = useCallback((): void => {
    const trigger = triggerRef.current;
    if (!trigger) {
      return;
    }
    const estimate = Math.min(rows.length * 36 + 8, 320);
    setMenuLayout(computeMenuLayout(trigger, estimate));
  }, [rows.length]);

  useLayoutEffect(() => {
    if (!open) {
      return;
    }
    updateMenuLayout();
  }, [open, updateMenuLayout, rows, value]);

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

  const pickRow = useCallback(
    (row: FavorFolderPickerRow): void => {
      onSelect(row);
      closeMenu();
    },
    [closeMenu, onSelect]
  );

  const rootClassName = [
    "filter-popup-anchor",
    "favor-folder-picker",
    stretch ? "favor-folder-picker--stretch" : "",
    className ?? ""
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <div ref={rootRef} className={rootClassName}>
      <button
        ref={triggerRef}
        type="button"
        className="favor-folder-picker-trigger"
        aria-label={ariaLabel}
        aria-haspopup="listbox"
        aria-expanded={open}
        title={selectedRow?.pathLabel ?? displayTitle}
        disabled={disabled}
        onMouseDown={(event) => {
          event.preventDefault();
          toggleMenu();
        }}
      >
        <span className="favor-folder-picker-icon" aria-hidden="true" />
        <span className="favor-folder-picker-label">{displayTitle}</span>
        <span className="favor-folder-picker-chevron" aria-hidden="true" />
      </button>

      {open && menuLayout
        ? createPortal(
            <FolderPickerMenu
              menuRef={menuRef}
              menuLayout={menuLayout}
              ariaLabel={ariaLabel}
              rows={rows}
              value={value}
              onPick={pickRow}
            />,
            document.body
          )
        : null}
    </div>
  );
}

type FolderPickerMenuProps = {
  menuRef: Ref<HTMLDivElement>;
  menuLayout: MenuLayout;
  ariaLabel: string;
  rows: readonly FavorFolderPickerRow[];
  value: string;
  onPick: (row: FavorFolderPickerRow) => void;
};

function FolderPickerMenu(props: FolderPickerMenuProps): JSX.Element {
  const { menuRef, menuLayout, ariaLabel, rows, value, onPick } = props;
  const normalizedValue = value || FAVOR_FOLDER_PICKER_HOME_ID;

  return (
    <div
      ref={menuRef}
      className={[
        "favor-folder-picker-menu",
        menuLayout.placement === "above" ? "favor-folder-picker-menu--above" : ""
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
      {rows.map((row) => {
        const rowId = row.id || FAVOR_FOLDER_PICKER_HOME_ID;
        const selected = rowId === normalizedValue;
        return (
          <button
            key={row.isHome ? "__home__" : row.id}
            type="button"
            role="option"
            aria-selected={selected}
            title={row.pathLabel ?? row.title}
            className={[
              "favor-folder-picker-option",
              row.isHome ? "favor-folder-picker-option--home" : "",
              selected ? "is-selected" : ""
            ]
              .filter(Boolean)
              .join(" ")}
            style={{ paddingLeft: `${10 + row.depth * DEPTH_INDENT_PX}px` }}
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => onPick(row)}
          >
            <span className="favor-folder-picker-option-label">{row.title}</span>
          </button>
        );
      })}
    </div>
  );
}
