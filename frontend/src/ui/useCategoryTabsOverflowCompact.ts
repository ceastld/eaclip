import { useCallback, useLayoutEffect, useRef, useState } from "react";

/** Compress before labels reach the strip edge. */
const FIT_MARGIN_PX = 4;

/** Extra container width before restoring text on tabs compressed from the right. */
const EXIT_HYSTERESIS_PX = 8;

type TabButtonWidths = {
  expanded: number;
  compact: number;
};

type TabButtonLayoutSnapshot = {
  flex: string;
  width: string;
  minWidth: string;
  flexShrink: string;
};

function readCategoryTabGapPx(tabs: HTMLElement): number {
  const gap = Number.parseFloat(window.getComputedStyle(tabs).columnGap || window.getComputedStyle(tabs).gap);
  return Number.isFinite(gap) ? gap : 4;
}

function snapshotTabButtonLayout(button: HTMLElement): TabButtonLayoutSnapshot {
  return {
    flex: button.style.flex,
    width: button.style.width,
    minWidth: button.style.minWidth,
    flexShrink: button.style.flexShrink
  };
}

function restoreTabButtonLayout(button: HTMLElement, snapshot: TabButtonLayoutSnapshot): void {
  button.style.flex = snapshot.flex;
  button.style.width = snapshot.width;
  button.style.minWidth = snapshot.minWidth;
  button.style.flexShrink = snapshot.flexShrink;
}

function withIntrinsicTabButtonWidths(tabs: HTMLElement, measure: (buttons: HTMLElement[]) => void): void {
  const buttons = Array.from(tabs.querySelectorAll<HTMLElement>(":scope > button"));
  const snapshots = buttons.map(snapshotTabButtonLayout);

  for (const button of buttons) {
    button.style.flex = "0 0 auto";
    button.style.width = "auto";
    button.style.minWidth = "auto";
    button.style.flexShrink = "0";
  }

  try {
    measure(buttons);
  } finally {
    buttons.forEach((button, index) => {
      restoreTabButtonLayout(button, snapshots[index]);
    });
  }
}

function measureCategoryTabButtonWidths(button: HTMLElement): TabButtonWidths {
  const text = button.querySelector<HTMLElement>(".category-tab-text");
  const hasIcon = button.querySelector(".category-tab-icon") != null;

  if (text) {
    text.style.display = "";
    // Measure as selected so cache stays valid when the active tab changes.
    text.style.fontWeight = "500";
  }
  const expanded = button.offsetWidth;

  if (text) {
    text.style.fontWeight = "";
  }

  if (!text || !hasIcon) {
    return { expanded, compact: expanded };
  }

  text.style.display = "none";
  const compact = button.offsetWidth;
  text.style.display = "";
  return { expanded, compact };
}

function totalCategoryTabsWidth(widths: TabButtonWidths[], iconOnlyFromRight: number, gapPx: number): number {
  if (widths.length === 0) {
    return 0;
  }

  let total = 0;
  const compactStart = Math.max(0, widths.length - iconOnlyFromRight);
  for (let index = 0; index < widths.length; index += 1) {
    total += index >= compactStart ? widths[index].compact : widths[index].expanded;
  }
  total += gapPx * (widths.length - 1);
  return total;
}

function computeIconOnlyFromRightCount(
  clientWidth: number,
  widths: TabButtonWidths[],
  gapPx: number,
  currentCount: number
): number {
  if (widths.length === 0) {
    return 0;
  }

  let nextCount = currentCount;

  while (nextCount > 0) {
    const widthIfExpandedOne = totalCategoryTabsWidth(widths, nextCount - 1, gapPx);
    if (widthIfExpandedOne <= clientWidth - EXIT_HYSTERESIS_PX - FIT_MARGIN_PX) {
      nextCount -= 1;
    } else {
      break;
    }
  }

  while (nextCount < widths.length) {
    const widthAtCurrent = totalCategoryTabsWidth(widths, nextCount, gapPx);
    if (widthAtCurrent <= clientWidth - FIT_MARGIN_PX) {
      break;
    }
    nextCount += 1;
  }

  return nextCount;
}

function computeMinimumIconOnlyFromRightCount(
  clientWidth: number,
  widths: TabButtonWidths[],
  gapPx: number
): number {
  let count = 0;
  while (count < widths.length) {
    if (totalCategoryTabsWidth(widths, count, gapPx) <= clientWidth - FIT_MARGIN_PX) {
      break;
    }
    count += 1;
  }
  return count;
}

/**
 * Keep-alive primary panels use `hidden` → `display: none` (0×0). Measuring then
 * collapses every tab to icon-only; showing the panel again expands labels (flash).
 */
function isCategoryTabsLayoutReady(tabs: HTMLElement): boolean {
  return tabs.clientWidth >= 1;
}

/**
 * Progressively hide tab labels from the right when the category strip is tight
 * (see app.css `.category-tab--icon-only`).
 *
 * Pass remeasure dependencies as separate arguments (not `[dep]` inline) so effects
 * do not rerun on every render due to a fresh array reference.
 */
export function useCategoryTabsOverflowCompact(...remeasureDeps: unknown[]) {
  const categoryTabsRef = useRef<HTMLDivElement | null>(null);
  const [iconOnlyFromRightCount, setIconOnlyFromRightCount] = useState(0);
  const iconOnlyFromRightCountRef = useRef(0);
  const tabWidthsRef = useRef<TabButtonWidths[]>([]);
  const gapPxRef = useRef(4);
  const pendingDomRemeasureRef = useRef(false);
  const suppressResizeObserverRef = useRef(false);
  const measureRafRef = useRef(0);

  const setIconOnlyFromRightCountIfChanged = useCallback((nextCount: number): void => {
    if (nextCount === iconOnlyFromRightCountRef.current) {
      return;
    }
    iconOnlyFromRightCountRef.current = nextCount;
    setIconOnlyFromRightCount(nextCount);
  }, []);

  const applyCountForClientWidth = useCallback((clientWidth: number, useHysteresis: boolean): void => {
    const widths = tabWidthsRef.current;
    if (widths.length === 0) {
      setIconOnlyFromRightCountIfChanged(0);
      return;
    }

    const nextCount = useHysteresis
      ? computeIconOnlyFromRightCount(
          clientWidth,
          widths,
          gapPxRef.current,
          iconOnlyFromRightCountRef.current
        )
      : computeMinimumIconOnlyFromRightCount(clientWidth, widths, gapPxRef.current);
    setIconOnlyFromRightCountIfChanged(nextCount);
  }, [setIconOnlyFromRightCountIfChanged]);

  const remeasureTabWidthsFromDom = useCallback((): boolean => {
    const tabs = categoryTabsRef.current;
    if (!tabs) {
      return false;
    }

    suppressResizeObserverRef.current = true;
    try {
      let measured = false;
      withIntrinsicTabButtonWidths(tabs, (buttons) => {
        if (buttons.length === 0) {
          tabWidthsRef.current = [];
          return;
        }
        tabWidthsRef.current = buttons.map(measureCategoryTabButtonWidths);
        gapPxRef.current = readCategoryTabGapPx(tabs);
        measured = true;
      });
      return measured;
    } finally {
      suppressResizeObserverRef.current = false;
    }
  }, []);

  const remeasureFromDomAndApply = useCallback((): void => {
    const tabs = categoryTabsRef.current;
    if (!tabs || !isCategoryTabsLayoutReady(tabs)) {
      // Preserve last good compact count while the keep-alive panel is hidden.
      return;
    }
    if (!remeasureTabWidthsFromDom()) {
      setIconOnlyFromRightCountIfChanged(0);
      return;
    }
    applyCountForClientWidth(tabs.clientWidth, false);
    window.requestAnimationFrame(() => {
      const tabsEl = categoryTabsRef.current;
      if (!tabsEl || !isCategoryTabsLayoutReady(tabsEl) || tabWidthsRef.current.length === 0) {
        return;
      }
      applyCountForClientWidth(tabsEl.clientWidth, false);
    });
  }, [applyCountForClientWidth, remeasureTabWidthsFromDom, setIconOnlyFromRightCountIfChanged]);

  const applyResizeOnly = useCallback((): void => {
    const tabs = categoryTabsRef.current;
    if (!tabs || !isCategoryTabsLayoutReady(tabs)) {
      return;
    }
    if (tabWidthsRef.current.length === 0) {
      remeasureFromDomAndApply();
      return;
    }
    applyCountForClientWidth(tabs.clientWidth, true);
  }, [applyCountForClientWidth, remeasureFromDomAndApply]);

  const scheduleResizeOnlyMeasure = useCallback((): void => {
    if (suppressResizeObserverRef.current || measureRafRef.current !== 0) {
      return;
    }
    measureRafRef.current = window.requestAnimationFrame(() => {
      measureRafRef.current = 0;
      applyResizeOnly();
    });
  }, [applyResizeOnly]);

  useLayoutEffect(() => {
    pendingDomRemeasureRef.current = true;
    iconOnlyFromRightCountRef.current = 0;
    setIconOnlyFromRightCount((current) => (current === 0 ? current : 0));
    // eslint-disable-next-line react-hooks/exhaustive-deps -- remeasure when tab strip content changes
  }, remeasureDeps);

  useLayoutEffect(() => {
    if (!pendingDomRemeasureRef.current || iconOnlyFromRightCount !== 0) {
      return;
    }
    pendingDomRemeasureRef.current = false;
    remeasureFromDomAndApply();
  }, [iconOnlyFromRightCount, remeasureFromDomAndApply, ...remeasureDeps]);

  useLayoutEffect(() => {
    remeasureFromDomAndApply();
  }, [remeasureFromDomAndApply]);

  useLayoutEffect(() => {
    const tabs = categoryTabsRef.current;
    if (!tabs || suppressResizeObserverRef.current || !isCategoryTabsLayoutReady(tabs)) {
      return;
    }
    if (tabs.scrollWidth <= tabs.clientWidth + 1) {
      return;
    }

    const buttonCount = tabs.querySelectorAll(":scope > button").length;
    if (iconOnlyFromRightCountRef.current >= buttonCount) {
      return;
    }

    setIconOnlyFromRightCountIfChanged(iconOnlyFromRightCountRef.current + 1);
  }, [iconOnlyFromRightCount, setIconOnlyFromRightCountIfChanged]);

  useLayoutEffect(() => {
    const el = categoryTabsRef.current;
    if (!el) {
      return;
    }
    const ro = new ResizeObserver(() => {
      scheduleResizeOnlyMeasure();
    });
    ro.observe(el);

    // Remeasure when keep-alive panel is shown again (RO may not fire if width is unchanged).
    let io: IntersectionObserver | null = null;
    if (typeof IntersectionObserver !== "undefined") {
      io = new IntersectionObserver(
        (entries) => {
          if (entries.some((entry) => entry.isIntersecting && entry.intersectionRatio > 0)) {
            scheduleResizeOnlyMeasure();
          }
        },
        { threshold: 0 }
      );
      io.observe(el);
    }

    return () => {
      ro.disconnect();
      io?.disconnect();
      if (measureRafRef.current !== 0) {
        window.cancelAnimationFrame(measureRafRef.current);
        measureRafRef.current = 0;
      }
    };
  }, [scheduleResizeOnlyMeasure]);

  const isCategoryTabIconOnly = useCallback(
    (index: number, totalTabs: number): boolean => index >= totalTabs - iconOnlyFromRightCount,
    [iconOnlyFromRightCount]
  );

  return { categoryTabsRef, iconOnlyFromRightCount, isCategoryTabIconOnly };
}
