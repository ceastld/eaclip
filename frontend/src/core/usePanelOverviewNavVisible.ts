import { useEffect, useState, type RefObject } from "react";

/** Minimum width reserved for panel tiles when the left nav is shown (lower = show nav on narrower hosts). */
export const PANEL_OVERVIEW_CONTENT_MIN_WIDTH = 160;

export function usePanelOverviewNavVisible(
  containerRef: RefObject<HTMLElement | null>,
  navWidth: number
): boolean {
  const [visible, setVisible] = useState(true);

  useEffect(() => {
    const el = containerRef.current;
    if (!el) {
      return;
    }

    const minOverviewWidth = navWidth + PANEL_OVERVIEW_CONTENT_MIN_WIDTH;
    const update = (): void => {
      setVisible(el.getBoundingClientRect().width >= minOverviewWidth);
    };

    update();
    const ro = new ResizeObserver(update);
    ro.observe(el);
    return () => ro.disconnect();
  }, [containerRef, navWidth]);

  return visible;
}
