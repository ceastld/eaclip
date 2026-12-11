import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type RefObject
} from "react";
import { createPortal } from "react-dom";
import { useNativeHoverPopup } from "../core/nativeHoverPopup";
import { useRetryableImageSrc } from "../core/useRetryableImageSrc";

function numsClose(a: number, b: number, tol = 0.75): boolean {
  return Math.abs(a - b) <= tol;
}

/** Above: pin preview bottom to `target.top - gap` via CSS `bottom` so it stays flush regardless of content height. */
type HoverAboveVertical =
  | { kind: "bottom"; bottomPx: number }
  | { kind: "top"; topPx: number };

type HoverPreviewLayoutSansItem =
  | {
      placement: "right";
      left: number;
      top: number;
      maxWidth: number;
      maxHeight: number;
    }
  | {
      placement: "above";
      left: number;
      maxWidth: number;
      maxHeight: number;
      vertical: HoverAboveVertical;
    };

type ClientRect = {
  left: number;
  top: number;
  right: number;
  bottom: number;
  width: number;
  height: number;
};

function toClientRect(r: DOMRectReadOnly): ClientRect {
  return {
    left: r.left,
    top: r.top,
    right: r.right,
    bottom: r.bottom,
    width: r.width,
    height: r.height
  };
}

function rectFromLtwh(left: number, top: number, w: number, h: number): ClientRect {
  return { left, top, right: left + w, bottom: top + h, width: w, height: h };
}

function intersects(a: ClientRect, b: ClientRect): boolean {
  return a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top;
}

/** Horizontal clamp into [margin, vw - margin - W]. */
function clampLeft(left: number, W: number, vw: number, margin: number): number {
  const minL = margin;
  const maxL = Math.max(margin, vw - margin - W);
  return Math.min(maxL, Math.max(minL, left));
}

/**
 * Clamp vertical position so the entire preview box stays inside [margin, vh - margin]
 * (fixed positioning / viewport). When box is taller than the viewport body, pins to top margin.
 */
function clampTopFullyVisible(top: number, boxH: number, vh: number, margin: number): number {
  const minTop = margin;
  const maxTop = Math.max(margin, vh - margin - boxH);
  return Math.min(maxTop, Math.max(minTop, top));
}

function computeHoverPreviewLayout(
  target: HTMLElement,
  measuredBoxHeightPx: number | null,
  aboveClampTop: boolean,
  vhForAboveBottom: number
): HoverPreviewLayoutSansItem {
  const thumb = toClientRect(target.getBoundingClientRect());
  const vw = window.innerWidth;
  const vh = window.innerHeight;
  const margin = 8;
  const gap = 4;
  const W = Math.min(720, Math.max(80, vw - margin * 2));
  const H = Math.min(680, Math.max(96, vh - margin * 2));

  const fitsRight = thumb.right + gap + W <= vw - margin + 1e-6;

  if (fitsRight) {
    const row = target.closest<HTMLElement>("li.item");
    const bottomAlign =
      row != null && row.isConnected ? row.getBoundingClientRect().bottom : thumb.bottom;

    const hPos =
      measuredBoxHeightPx != null &&
      Number.isFinite(measuredBoxHeightPx) &&
      measuredBoxHeightPx > 2
        ? Math.min(measuredBoxHeightPx, H)
        : H;

    let left = thumb.right + gap;
    left = clampLeft(left, W, vw, margin);
    left = Math.max(thumb.right + gap, left);

    let top = bottomAlign - hPos;
    top = clampTopFullyVisible(top, hPos, vh, margin);

    return { placement: "right", left, top, maxWidth: W, maxHeight: H };
  }

  let left = thumb.left + thumb.width / 2 - W / 2;
  left = clampLeft(left, W, vw, margin);

  if (aboveClampTop) {
    return {
      placement: "above",
      left,
      maxWidth: W,
      maxHeight: H,
      vertical: { kind: "top", topPx: margin }
    };
  }

  // Preview bottom edge at viewport Y = thumb.top - gap  →  bottom CSS = vh - (thumb.top - gap)
  const bottomPx = vhForAboveBottom - thumb.top + gap;

  const previewApprox = rectFromLtwh(left, thumb.top - gap - H, W, H);
  if (intersects(previewApprox, thumb) && thumb.right + gap + W <= vw - margin + 1e-6) {
    return computeHoverPreviewLayoutWithPlacementRight(
      target,
      measuredBoxHeightPx,
      W,
      H,
      vw,
      vh,
      margin,
      gap
    );
  }

  return {
    placement: "above",
    left,
    maxWidth: W,
    maxHeight: H,
    vertical: { kind: "bottom", bottomPx }
  };
}

function computeHoverPreviewLayoutWithPlacementRight(
  target: HTMLElement,
  measuredBoxHeightPx: number | null,
  W: number,
  H: number,
  vw: number,
  vh: number,
  margin: number,
  gap: number
): HoverPreviewLayoutSansItem {
  const thumb = toClientRect(target.getBoundingClientRect());
  const row = target.closest<HTMLElement>("li.item");
  const bottomAlign =
    row != null && row.isConnected ? row.getBoundingClientRect().bottom : thumb.bottom;
  const hPos =
    measuredBoxHeightPx != null &&
    Number.isFinite(measuredBoxHeightPx) &&
    measuredBoxHeightPx > 2
      ? Math.min(measuredBoxHeightPx, H)
      : H;
  let left = thumb.right + gap;
  left = clampLeft(left, W, vw, margin);
  left = Math.max(thumb.right + gap, left);
  let top = bottomAlign - hPos;
  top = clampTopFullyVisible(top, hPos, vh, margin);
  return { placement: "right", left, top, maxWidth: W, maxHeight: H };
}

export type ClipImageHoverPreviewPortalProps = {
  open: boolean;
  target: HTMLElement | null;
  imageSrc: string;
  metaLine?: string;
  imageZoomStyle?: CSSProperties;
  scrollRootRef?: RefObject<HTMLElement | null>;
  /** Called when the hover target leaves the list viewport (or browser viewport if no scroll root). */
  onTargetNotVisible?: () => void;
  onMouseEnter?: () => void;
  onMouseLeave?: () => void;
};

export function ClipImageHoverPreviewPortal(props: ClipImageHoverPreviewPortalProps): JSX.Element | null {
  const { open, target, imageSrc, metaLine, imageZoomStyle, scrollRootRef, onTargetNotVisible, onMouseEnter, onMouseLeave } =
    props;

  const { resolvedSrc: resolvedImageSrc, loadFailed, onImageError } = useRetryableImageSrc(imageSrc);
  const native = useNativeHoverPopup(open, target, resolvedImageSrc, metaLine, true);

  const [layoutTick, setLayoutTick] = useState(0);
  const measuredHeightRef = useRef<number | null>(null);
  const aboveClampTopRef = useRef(false);
  const boxRef = useRef<HTMLDivElement | null>(null);

  const bumpLayout = useCallback((): void => {
    setLayoutTick((x) => x + 1);
  }, []);

  const onTargetNotVisibleRef = useRef(onTargetNotVisible);
  onTargetNotVisibleRef.current = onTargetNotVisible;

  useEffect(() => {
    if (!open) {
      measuredHeightRef.current = null;
      aboveClampTopRef.current = false;
    }
  }, [open]);

  useEffect(() => {
    measuredHeightRef.current = null;
    aboveClampTopRef.current = false;
  }, [target]);

  const layout =
    open && !native && target?.isConnected
      ? computeHoverPreviewLayout(
          target,
          measuredHeightRef.current,
          aboveClampTopRef.current,
          typeof window !== "undefined" ? window.innerHeight : 600
        )
      : null;

  useLayoutEffect(() => {
    if (native || !open || !target?.isConnected) {
      return;
    }
    const el = boxRef.current;
    if (!el) {
      return;
    }
    const L = computeHoverPreviewLayout(
      target,
      measuredHeightRef.current,
      aboveClampTopRef.current,
      window.innerHeight
    );

    if (L.placement === "right") {
      const h = el.getBoundingClientRect().height;
      if (h < 2) {
        return;
      }
      const prev = measuredHeightRef.current;
      if (prev != null && numsClose(prev, h)) {
        return;
      }
      measuredHeightRef.current = h;
      bumpLayout();
      return;
    }

    if (L.placement === "above" && L.vertical.kind === "bottom") {
      const margin = 8;
      const topPx = el.getBoundingClientRect().top;
      if (topPx < margin - 0.5 && !aboveClampTopRef.current) {
        aboveClampTopRef.current = true;
        bumpLayout();
      }
    }

    if (L.placement === "above" && L.vertical.kind === "top") {
      const margin = 8;
      const gap = 4;
      const thumb = target.getBoundingClientRect();
      const h = el.getBoundingClientRect().height;
      const idealTop = thumb.top - gap - h;
      if (idealTop >= margin - 0.5 && aboveClampTopRef.current) {
        aboveClampTopRef.current = false;
        bumpLayout();
      }
    }
  }, [native, open, target, layoutTick, bumpLayout]);

  useEffect(() => {
    if (native || !open) {
      return;
    }
    const onResize = (): void => {
      bumpLayout();
    };
    window.addEventListener("resize", onResize);
    const scrollRoot = scrollRootRef?.current;
    const onScroll = (): void => {
      bumpLayout();
    };
    scrollRoot?.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      window.removeEventListener("resize", onResize);
      scrollRoot?.removeEventListener("scroll", onScroll);
    };
  }, [native, open, bumpLayout, scrollRootRef]);

  useEffect(() => {
    if (!open || !target?.isConnected) {
      return;
    }
    const ro = new ResizeObserver(() => {
      bumpLayout();
    });
    ro.observe(target);
    return () => {
      ro.disconnect();
    };
  }, [open, target, bumpLayout]);

  /**
   * Hide preview when the thumbnail scrolls out of the list scrollport (or out of the browser viewport
   * if no scroll root). Covers list scroll, page scroll, and resize without polling.
   */
  useEffect(() => {
    if (!open || !target?.isConnected || typeof IntersectionObserver === "undefined") {
      return;
    }

    let cancelled = false;
    let io: IntersectionObserver | null = null;
    const raf = window.requestAnimationFrame(() => {
      if (cancelled) {
        return;
      }
      const root = scrollRootRef?.current;
      if (root != null && !root.isConnected) {
        return;
      }
      if (root != null && !root.contains(target)) {
        onTargetNotVisibleRef.current?.();
        return;
      }

      io = new IntersectionObserver(
        (entries) => {
          const e = entries[0];
          if (e && !e.isIntersecting) {
            onTargetNotVisibleRef.current?.();
          }
        },
        {
          root: root?.isConnected ? root : null,
          rootMargin: "0px",
          threshold: 0
        }
      );
      io.observe(target);
    });

    return () => {
      cancelled = true;
      window.cancelAnimationFrame(raf);
      io?.disconnect();
    };
  }, [open, target, scrollRootRef]);

  if (native || !open || !target?.isConnected || !layout || loadFailed || typeof document === "undefined") {
    return null;
  }

  const imgMaxH = Math.min(layout.maxHeight, Math.max(24, layout.maxHeight - 40));
  const imgMaxW = layout.maxWidth;

  const positionStyle: CSSProperties =
    layout.placement === "right"
      ? { left: `${layout.left}px`, top: `${layout.top}px`, bottom: "auto" }
      : layout.vertical.kind === "bottom"
        ? { left: `${layout.left}px`, top: "auto", bottom: `${layout.vertical.bottomPx}px` }
        : { left: `${layout.left}px`, top: `${layout.vertical.topPx}px`, bottom: "auto" };

  return createPortal(
    <div
      ref={boxRef}
      className="clip-image-hover-preview"
      style={{
        ...positionStyle,
        maxWidth: `${layout.maxWidth}px`,
        maxHeight: `${layout.maxHeight}px`
      }}
      onMouseEnter={onMouseEnter}
      onMouseLeave={onMouseLeave}
      role="tooltip"
    >
      <img
        key={resolvedImageSrc}
        className="clip-image-hover-preview-img"
        src={resolvedImageSrc}
        alt=""
        decoding="async"
        onError={onImageError}
        style={{
          ...(imageZoomStyle ?? {}),
          maxWidth: `${imgMaxW}px`,
          maxHeight: `${imgMaxH}px`
        }}
      />
      {metaLine ? (
        <div className="clip-image-hover-preview-meta" aria-hidden="true">
          {metaLine}
        </div>
      ) : null}
    </div>,
    document.body
  );
}
