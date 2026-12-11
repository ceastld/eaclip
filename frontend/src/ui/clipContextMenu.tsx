import type { MouseEvent, RefObject } from "react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useLocation } from "react-router-dom";
import { getNativeContextMenuPopup, hasNativeContextMenuSession, openNativeContextMenuSession } from "../core/nativeContextMenuPopup";
import type { FaIconGlyph } from "./clipListItemFaIcons";
import { ClipListItemFaIcon } from "./clipListItemFaIcons";
import {
  clipContextMenuTilesClass,
  estimateLaidOutMenuSize,
  layoutClipContextMenu,
  resolveClipContextMenuIcon,
  resolveClipContextMenuTileLabel
} from "./clipContextMenuChrome";

export type ClipContextMenuAction = {
  kind: "action";
  key: string;
  label: string;
  danger?: boolean;
  /** Quicker-style icon+label cell. Consecutive tiles form a horizontal strip. */
  layout?: "tile" | "row";
  icon?: FaIconGlyph;
  tileLabel?: string;
  onClick: () => void;
};

export type ClipContextMenuEntry =
  | ClipContextMenuAction
  | { kind: "separator"; key: string }
  | { kind: "label"; key: string; label: string };

export type ClipContextMenuState = {
  x: number;
  y: number;
  /** Pointer used to re-place after measuring the real menu size. */
  originX: number;
  originY: number;
  /** Only when the natural menu is taller than the window. */
  maxHeight?: number;
  entries: ClipContextMenuEntry[];
};

export type ClipContextMenuPlacement = {
  x: number;
  y: number;
  maxHeight?: number;
};

const VIEWPORT_MARGIN_PX = 8;

/**
 * Estimate menu height from entries (matches `.clip-context-menu` padding/gaps).
 */
export function estimateClipContextMenuHeight(entries: ClipContextMenuEntry[]): number {
  return estimateLaidOutMenuSize(entries).height;
}

function estimateClipContextMenuWidth(entries: ClipContextMenuEntry[]): number {
  return estimateLaidOutMenuSize(entries).width;
}

/**
 * Place a menu inside the window. Prefer the pointer as the top-left, then
 * shift the whole menu (do not shrink) so it stays in-bounds. Height is capped
 * only when the natural size exceeds the window.
 */
export function placeClipContextMenuInViewport(args: {
  preferredX: number;
  preferredY: number;
  menuWidth: number;
  menuHeight: number;
  viewportWidth: number;
  viewportHeight: number;
  margin?: number;
}): ClipContextMenuPlacement {
  const margin = args.margin ?? VIEWPORT_MARGIN_PX;
  const availW = Math.max(1, args.viewportWidth - 2 * margin);
  const availH = Math.max(1, args.viewportHeight - 2 * margin);
  const width = Math.min(Math.max(0, args.menuWidth), availW);
  const naturalHeight = Math.max(0, args.menuHeight);
  const needsHeightCap = naturalHeight > availH;
  const height = needsHeightCap ? availH : naturalHeight;

  let x = args.preferredX;
  let y = args.preferredY;
  if (x + width > args.viewportWidth - margin) {
    x = args.viewportWidth - margin - width;
  }
  if (x < margin) {
    x = margin;
  }
  if (y + height > args.viewportHeight - margin) {
    y = args.viewportHeight - margin - height;
  }
  if (y < margin) {
    y = margin;
  }

  return needsHeightCap ? { x, y, maxHeight: availH } : { x, y };
}

/**
 * Viewport client coords for a `position: fixed` menu.
 * Menu must render via portal to `document.body` so fixed coords stay viewport-relative
 * (Dev Preview simulated window can create a fixed containing block via backdrop-filter / overflow).
 */
export function openClipContextMenuAtPoint(
  clientX: number,
  clientY: number,
  entries: ClipContextMenuEntry[]
): ClipContextMenuState {
  const placed = placeClipContextMenuInViewport({
    preferredX: clientX,
    preferredY: clientY,
    menuWidth: estimateClipContextMenuWidth(entries),
    menuHeight: estimateClipContextMenuHeight(entries),
    viewportWidth: window.innerWidth,
    viewportHeight: window.innerHeight
  });
  return {
    x: placed.x,
    y: placed.y,
    originX: clientX,
    originY: clientY,
    maxHeight: placed.maxHeight,
    entries
  };
}

export function openClipContextMenuAt(
  event: MouseEvent<HTMLElement> | globalThis.MouseEvent,
  entries: ClipContextMenuEntry[]
): ClipContextMenuState {
  event.preventDefault();
  return openClipContextMenuAtPoint(event.clientX, event.clientY, entries);
}

export function useClipContextMenuDismiss(
  menu: ClipContextMenuState | null,
  onDismiss: () => void,
  menuRef: RefObject<HTMLDivElement>
): void {
  useEffect(() => {
    if (!menu) {
      return;
    }
    const isInsideMenu = (target: EventTarget | null): boolean => {
      return menuRef.current != null
        && target instanceof Node
        && menuRef.current.contains(target);
    };

    const onPointerDown = (event: globalThis.MouseEvent): void => {
      if (isInsideMenu(event.target)) {
        return;
      }
      // Right-click outside the current menu should drop stale state first so the next
      // contextmenu event can reopen immediately, even if the previous menu vanished visually.
      if (event.button !== 2) {
        onDismiss();
      }
    };
    const onContextMenu = (event: globalThis.MouseEvent): void => {
      if (!isInsideMenu(event.target)) {
        onDismiss();
      }
    };
    const onEscape = (event: globalThis.KeyboardEvent): void => {
      if (event.key === "Escape") {
        onDismiss();
      }
    };
    const onAnyScroll = (event: Event): void => {
      // Allow scrolling inside a max-height menu; only dismiss on outer page/viewport scroll.
      const target = event.target;
      if (
        menuRef.current &&
        target instanceof Node &&
        (target === menuRef.current || menuRef.current.contains(target))
      ) {
        return;
      }
      onDismiss();
    };
    const onWheel = (event: globalThis.WheelEvent): void => {
      if (!isInsideMenu(event.target)) {
        onDismiss();
      }
    };
    const onViewportChange = (): void => {
      onDismiss();
    };
    const onBlur = (): void => {
      // Clicking the separate WebView blurs this document before its click
      // result arrives. Its native lease handles outside clicks and Escape;
      // keep the originating callback alive until that session responds.
      if (!hasNativeContextMenuSession(menu)) onDismiss();
    };
    document.addEventListener("mousedown", onPointerDown, true);
    document.addEventListener("contextmenu", onContextMenu, true);
    window.addEventListener("keydown", onEscape);
    window.addEventListener("scroll", onAnyScroll, true);
    window.addEventListener("wheel", onWheel, { capture: true, passive: true });
    window.addEventListener("blur", onBlur);
    window.addEventListener("resize", onViewportChange);
    return () => {
      document.removeEventListener("mousedown", onPointerDown, true);
      document.removeEventListener("contextmenu", onContextMenu, true);
      window.removeEventListener("keydown", onEscape);
      window.removeEventListener("scroll", onAnyScroll, true);
      window.removeEventListener("wheel", onWheel, true);
      window.removeEventListener("blur", onBlur);
      window.removeEventListener("resize", onViewportChange);
    };
  }, [menu, onDismiss, menuRef]);
}

type ClipContextMenuOverlayProps = {
  menu: ClipContextMenuState | null;
  menuRef: RefObject<HTMLDivElement>;
  ariaLabel: string;
  onDismiss: () => void;
};

/** Shared display only; native popup entries receive callbacks from their session. */
export function ClipContextMenuContents({ entries }: { entries: ClipContextMenuEntry[] }): JSX.Element {
  return <>{layoutClipContextMenu(entries).map((block) => {
    if (block.kind === "separator") return <div key={block.key} className="clip-context-menu-separator" />;
    if (block.kind === "label") return <div key={block.key} className="clip-context-menu-label">{block.label}</div>;
    if (block.kind === "tiles") {
      return <div key={block.key} className={clipContextMenuTilesClass(block.items.length, block.compact)} role="group">
        {block.items.map((item) => {
          const icon = resolveClipContextMenuIcon(item);
          return <button key={item.key} type="button" role="menuitem" aria-label={item.label} title={item.label}
            className={`clip-context-menu-tile${item.danger ? " danger" : ""}`} onClick={item.onClick}>
            {icon ? <span className="clip-context-menu-tile-icon" aria-hidden>
              <ClipListItemFaIcon glyph={icon} size={block.compact ? 16 : 18} />
            </span> : null}
            <span className="clip-context-menu-tile-label">{resolveClipContextMenuTileLabel(item, block.compact)}</span>
          </button>;
        })}
      </div>;
    }
    const icon = resolveClipContextMenuIcon(block.item);
    return <button key={block.item.key} type="button" role="menuitem"
      className={`clip-context-menu-item${block.item.danger ? " danger" : ""}`} onClick={block.item.onClick}>
      {icon ? <span className="clip-context-menu-item-icon" aria-hidden>
        <ClipListItemFaIcon glyph={icon} size={16} />
      </span> : null}
      <span className="clip-context-menu-item-label">{block.item.label}</span>
    </button>;
  })}</>;
}

function ClipContextMenuPortal(props: {
  menu: ClipContextMenuState;
  menuRef: RefObject<HTMLDivElement>;
  ariaLabel: string;
}): JSX.Element {
  const { menu, menuRef, ariaLabel } = props;

  // Measure the natural size, then shift the whole menu into the window.
  useLayoutEffect(() => {
    const el = menuRef.current;
    if (!el) {
      return;
    }
    const placeMeasuredMenu = (): void => {
      // scrollHeight preserves the natural content height when the viewport caps the menu.
      // Leave that cap in place while measuring so ResizeObserver can converge without
      // repeatedly expanding and collapsing the menu.
      const placed = placeClipContextMenuInViewport({
        preferredX: menu.originX,
        preferredY: menu.originY,
        menuWidth: Math.ceil(el.offsetWidth),
        menuHeight: Math.ceil(Math.max(el.offsetHeight, el.scrollHeight + el.offsetHeight - el.clientHeight)),
        viewportWidth: window.innerWidth,
        viewportHeight: window.innerHeight
      });
      const style = {
        left: `${placed.x}px`,
        top: `${placed.y}px`,
        maxHeight: placed.maxHeight != null ? `${placed.maxHeight}px` : "none",
        overflowY: placed.maxHeight != null ? "auto" : "visible"
      };
      for (const [property, value] of Object.entries(style)) {
        if (el.style.getPropertyValue(property.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`)) !== value) {
          el.style.setProperty(property.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`), value);
        }
      }
    };
    placeMeasuredMenu();
    const observer = new ResizeObserver(placeMeasuredMenu);
    observer.observe(el);
    // A capped menu does not itself resize when a row wraps or fonts finish loading.
    for (const child of Array.from(el.children)) {
      observer.observe(child);
    }
    return () => observer.disconnect();
  }, [menu, menuRef]);

  // Portal to body so position:fixed + clientX/Y stay viewport-aligned in Dev Preview
  // simulated windows (ancestors may establish a fixed containing block).
  return createPortal(
    <div
      ref={menuRef}
      className="clip-context-menu"
      data-clip-portal-overlay=""
      style={{
        left: `${menu.x}px`,
        top: `${menu.y}px`,
        ...(menu.maxHeight != null
          ? { maxHeight: `${menu.maxHeight}px`, overflowY: "auto" }
          : { overflowY: "visible" })
      }}
      role="menu"
      aria-label={ariaLabel}
    >
      <ClipContextMenuContents entries={menu.entries} />
    </div>,
    document.body
  );
}

export function ClipContextMenuOverlay(props: ClipContextMenuOverlayProps): JSX.Element | null {
  const { menu, menuRef, ariaLabel, onDismiss } = props;
  const latest = useRef({ menu, onDismiss });
  latest.current = { menu, onDismiss };
  const [fallbackMenu, setFallbackMenu] = useState<ClipContextMenuState | null>(null);
  const location = useLocation();
  const route = `${location.pathname}${location.search}`;
  const previousRoute = useRef(route);
  const native = menu != null && getNativeContextMenuPopup() != null && fallbackMenu !== menu;
  useLayoutEffect(() => {
    if (previousRoute.current !== route) {
      previousRoute.current = route;
      if (menu) latest.current.onDismiss();
      return;
    }
    if (!menu || !native) return;
    const session = openNativeContextMenuSession({
      menu, ariaLabel,
      onDismiss: () => { if (latest.current.menu === menu) latest.current.onDismiss(); },
      onFallback: () => { if (latest.current.menu === menu) setFallbackMenu(menu); }
    });
    if (!session) setFallbackMenu(menu);
    return () => session?.dispose();
  }, [menu, ariaLabel, native, route]);
  if (!menu) {
    return null;
  }
  if (native) return null;
  return <ClipContextMenuPortal menu={menu} menuRef={menuRef} ariaLabel={ariaLabel} />;
}
