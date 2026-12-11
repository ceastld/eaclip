import { useLayoutEffect, useState, type RefObject } from "react";
import type { ClipHostTitleBarNavItem } from "./clipboardHostTitleBar";

const NAV_ITEM_GAP_PX = 4;
/** Minimum draggable strip kept in the title bar center column. */
const TITLEBAR_CENTER_DRAG_MIN_PX = 40;

function pathnameMatchesNavItem(pathname: string, item: ClipHostTitleBarNavItem): boolean {
  if (item.to === "/clipboard") {
    return pathname === "/clipboard" || pathname.startsWith("/clipboard/");
  }
  return pathname === item.to || pathname.startsWith(`${item.to}/`);
}

function readHorizontalPadding(el: HTMLElement): number {
  const style = getComputedStyle(el);
  return parseFloat(style.paddingLeft) + parseFloat(style.paddingRight);
}

function readGridColumnGap(el: HTMLElement): number {
  const style = getComputedStyle(el);
  const raw = style.columnGap || style.gap || "6px";
  const parsed = parseFloat(raw);
  return Number.isFinite(parsed) ? parsed : 6;
}

export function useClipHostTitleBarNavFit(
  headerRef: RefObject<HTMLElement | null>,
  leftRef: RefObject<HTMLElement | null>,
  rightRef: RefObject<HTMLElement | null>,
  measureRef: RefObject<HTMLElement | null>,
  items: readonly ClipHostTitleBarNavItem[],
  activePathname: string
): readonly ClipHostTitleBarNavItem[] {
  const [visibleItems, setVisibleItems] = useState<readonly ClipHostTitleBarNavItem[]>(items);

  useLayoutEffect(() => {
    const header = headerRef.current;
    const left = leftRef.current;
    const right = rightRef.current;
    const measure = measureRef.current;
    if (!header || !left || !right || !measure) {
      return;
    }

    const recompute = (): void => {
      const widthById = new Map<string, number>();
      measure.querySelectorAll<HTMLElement>("[data-nav-measure-id]").forEach((el) => {
        const id = el.dataset.navMeasureId;
        if (id) {
          widthById.set(id, el.getBoundingClientRect().width);
        }
      });

      const reservedLeft = Array.from(left.children).reduce((sum, child) => {
        if (child === measure || child.classList.contains("clip-host-titlebar-nav")) {
          return sum;
        }
        return sum + child.getBoundingClientRect().width;
      }, 0);

      const loadHintEl = left.querySelector<HTMLElement>(".clip-host-titlebar-load-hint");
      const loadHintWidth = loadHintEl?.getBoundingClientRect().width ?? 0;
      const loadHintGap = loadHintWidth > 0 ? 8 : 0;

      const gridGap = readGridColumnGap(header);
      const available =
        header.getBoundingClientRect().width -
        readHorizontalPadding(header) -
        right.getBoundingClientRect().width -
        reservedLeft -
        gridGap * 2 -
        TITLEBAR_CENTER_DRAG_MIN_PX -
        loadHintWidth -
        loadHintGap;

      const picked: ClipHostTitleBarNavItem[] = [];
      let used = 0;

      for (const item of items) {
        const itemWidth = widthById.get(item.id) ?? 0;
        const gap = picked.length > 0 ? NAV_ITEM_GAP_PX : 0;
        const forceVisible = pathnameMatchesNavItem(activePathname, item);
        const fits = used + gap + itemWidth <= available;

        if (!item.optionalWhenNarrow || forceVisible || fits) {
          picked.push(item);
          used += gap + itemWidth;
          continue;
        }

        if (item.optionalWhenNarrow) {
          continue;
        }

        picked.push(item);
        used += gap + itemWidth;
      }

      setVisibleItems((prev) => {
        if (
          prev.length === picked.length &&
          prev.every((entry, index) => entry.id === picked[index]?.id)
        ) {
          return prev;
        }
        return picked;
      });
    };

    recompute();
    const ro = new ResizeObserver(recompute);
    ro.observe(header);
    ro.observe(right);
    return () => ro.disconnect();
  }, [activePathname, headerRef, items, leftRef, measureRef, rightRef]);

  return visibleItems;
}
