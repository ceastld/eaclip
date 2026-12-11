import { useCallback, useEffect, useLayoutEffect, useReducer, useRef, useState } from "react";
import {
  getClipImageDpiCompensationLinear,
  getClipImageDpiCompensationZoomStyle,
  getPanZoomDisplayedPercent,
  snapPanZoomTranslateCssToDevicePixel
} from "../core/clipRasterDisplayScale";

const MIN_SCALE = 0.125;
const MAX_SCALE = 12;

type ViewState = {
  scale: number;
  tx: number;
  ty: number;
};

type ViewerAction =
  | { type: "reset" }
  | { type: "wheelZoom"; mx: number; my: number; factor: number; dpiLinear: number }
  | { type: "pan"; dx: number; dy: number }
  | { type: "snapTranslate" }
  | { type: "fit"; cw: number; ch: number; nw: number; nh: number; capAtOne?: boolean; dpiLinear: number }
  | { type: "oneToOne"; cw: number; ch: number; nw: number; nh: number; dpiLinear: number }
  | { type: "zoomButton"; cw: number; ch: number; factor: number; dpiLinear: number };

function withSnappedTranslate(v: Pick<ViewState, "tx" | "ty" | "scale">): Pick<ViewState, "tx" | "ty" | "scale"> {
  const { tx, ty } = snapPanZoomTranslateCssToDevicePixel(v.tx, v.ty);
  return { ...v, tx, ty };
}

/** Clamp by effective visual scale = internal * dpiLinear (matches list / hover preview DPI zoom). */
function clampPanZoomInternalScale(internal: number, dpiLinear: number): number {
  const z = dpiLinear > 0 ? dpiLinear : 1;
  const visual = internal * z;
  const v = Math.min(MAX_SCALE, Math.max(MIN_SCALE, visual));
  return v / z;
}

const initialView: ViewState = { scale: 1, tx: 0, ty: 0 };

function reduce(state: ViewState, action: ViewerAction): ViewState {
  switch (action.type) {
    case "reset":
      return initialView;
    case "wheelZoom": {
      const nextScale = clampPanZoomInternalScale(state.scale * action.factor, action.dpiLinear);
      if (nextScale === state.scale) {
        return state;
      }
      const cx = (action.mx - state.tx) / state.scale;
      const cy = (action.my - state.ty) / state.scale;
      return withSnappedTranslate({
        scale: nextScale,
        tx: action.mx - cx * nextScale,
        ty: action.my - cy * nextScale
      });
    }
    case "pan":
      return { ...state, tx: state.tx + action.dx, ty: state.ty + action.dy };
    case "snapTranslate": {
      const next = withSnappedTranslate(state);
      if (next.tx === state.tx && next.ty === state.ty) {
        return state;
      }
      return { ...state, tx: next.tx, ty: next.ty };
    }
    case "fit": {
      const { cw, ch, nw, nh, capAtOne, dpiLinear } = action;
      if (nw <= 0 || nh <= 0 || cw <= 0 || ch <= 0) {
        return state;
      }
      const z = dpiLinear > 0 ? dpiLinear : 1;
      const fitVisual = Math.min(cw / nw, ch / nh);
      const rawVisual = capAtOne ? Math.min(fitVisual, 1) : fitVisual;
      const scale = clampPanZoomInternalScale(rawVisual / z, z);
      return withSnappedTranslate({
        scale,
        tx: (cw - nw * z * scale) / 2,
        ty: (ch - nh * z * scale) / 2
      });
    }
    case "oneToOne": {
      const { cw, ch, nw, nh, dpiLinear } = action;
      const z = dpiLinear > 0 ? dpiLinear : 1;
      // Transform stays 1; DPI is expressed only via img `zoom` (e.g. 80% at 125% host). Toolbar shows visual = 1*z → 80%.
      const scale = clampPanZoomInternalScale(1, z);
      return withSnappedTranslate({
        scale,
        tx: (cw - nw * z * scale) / 2,
        ty: (ch - nh * z * scale) / 2
      });
    }
    case "zoomButton": {
      const { cw, ch, factor, dpiLinear } = action;
      const mx = cw / 2;
      const my = ch / 2;
      const nextScale = clampPanZoomInternalScale(state.scale * factor, dpiLinear);
      if (nextScale === state.scale) {
        return state;
      }
      const cx = (mx - state.tx) / state.scale;
      const cy = (my - state.ty) / state.scale;
      return withSnappedTranslate({
        scale: nextScale,
        tx: mx - cx * nextScale,
        ty: my - cy * nextScale
      });
    }
    default:
      return state;
  }
}

export type PanZoomImageViewerProps = {
  src: string;
  alt?: string;
  /** Toolbar `aria-label` for assistive tech */
  toolbarAriaLabel?: string;
  /** Hint below viewport; pass `null` to hide */
  hintText?: string | null;
  /** Override toolbar button captions (e.g. i18n) */
  labels?: Partial<typeof defaultLabels>;
};

const defaultLabels = {
  fit: "适配",
  oneToOne: "1:1"
} as const;

const defaultHint = "滚轮缩放，拖拽平移；双击恢复默认视图（适配与 1:1 中取较小缩放）。";

/**
 * Image viewport with wheel zoom (cursor-anchored), drag pan, fit / 1:1 / zoom buttons.
 * Default scale after load: min(contain-in-viewport scale, 1) — never default-upscale past 1:1.
 * Domain-agnostic: only needs image URL and optional copy.
 */
export function PanZoomImageViewer(props: PanZoomImageViewerProps): JSX.Element {
  const {
    src,
    alt = "",
    toolbarAriaLabel = "Image preview",
    hintText = defaultHint,
    labels: labelsProp
  } = props;
  const labels = { ...defaultLabels, ...labelsProp };
  const viewportRef = useRef<HTMLDivElement>(null);
  const [state, dispatch] = useReducer(reduce, initialView);
  const [natural, setNatural] = useReducer(
    (_: { w: number; h: number }, next: { w: number; h: number }) => next,
    { w: 0, h: 0 }
  );
  const naturalRef = useRef({ w: 0, h: 0 });
  const firstFitPendingRef = useRef(true);
  const [layoutReveal, setLayoutReveal] = useState(false);
  const dragRef = useRef<{ pointerId: number; lastX: number; lastY: number } | null>(null);

  const measureAndFit = useCallback(() => {
    const el = viewportRef.current;
    const { w: nw, h: nh } = naturalRef.current;
    if (!el || nw <= 0 || nh <= 0) {
      return;
    }
    const dpiLinear = getClipImageDpiCompensationLinear();
    dispatch({
      type: "fit",
      cw: el.clientWidth,
      ch: el.clientHeight,
      nw,
      nh,
      capAtOne: true,
      dpiLinear
    });
    setLayoutReveal(true);
  }, []);

  const tryApplyInitialFit = useCallback((): void => {
    if (!firstFitPendingRef.current) {
      return;
    }
    const el = viewportRef.current;
    const { w: nw, h: nh } = naturalRef.current;
    if (!el || nw <= 0 || nh <= 0) {
      return;
    }
    const cw = el.clientWidth;
    const ch = el.clientHeight;
    if (cw <= 1 || ch <= 1) {
      return;
    }
    const dpiLinear = getClipImageDpiCompensationLinear();
    dispatch({
      type: "fit",
      cw,
      ch,
      nw,
      nh,
      capAtOne: true,
      dpiLinear
    });
    firstFitPendingRef.current = false;
    setLayoutReveal(true);
  }, []);

  useLayoutEffect(() => {
    naturalRef.current = { w: 0, h: 0 };
    setNatural({ w: 0, h: 0 });
    dispatch({ type: "reset" });
    firstFitPendingRef.current = true;
    setLayoutReveal(false);

    const el = viewportRef.current;
    if (!el || typeof ResizeObserver === "undefined") {
      return;
    }
    const ro = new ResizeObserver(() => {
      tryApplyInitialFit();
    });
    ro.observe(el);
    tryApplyInitialFit();
    return () => {
      ro.disconnect();
    };
  }, [src, tryApplyInitialFit]);

  const onImgLoad = useCallback(
    (e: React.SyntheticEvent<HTMLImageElement>) => {
      const img = e.currentTarget;
      const nw = img.naturalWidth;
      const nh = img.naturalHeight;
      naturalRef.current = { w: nw, h: nh };
      setNatural({ w: nw, h: nh });
      tryApplyInitialFit();
    },
    [tryApplyInitialFit]
  );

  useEffect(() => {
    const el = viewportRef.current;
    if (!el) {
      return;
    }
    const onWheelNative = (e: WheelEvent): void => {
      e.preventDefault();
      if (natural.w <= 0) {
        return;
      }
      const rect = el.getBoundingClientRect();
      const mx = e.clientX - rect.left;
      const my = e.clientY - rect.top;
      const delta = -e.deltaY * 0.0015;
      const factor = Math.exp(delta);
      dispatch({
        type: "wheelZoom",
        mx,
        my,
        factor,
        dpiLinear: getClipImageDpiCompensationLinear()
      });
    };
    el.addEventListener("wheel", onWheelNative, { passive: false });
    return () => {
      el.removeEventListener("wheel", onWheelNative);
    };
  }, [natural.w, natural.h]);

  const onPointerDown = useCallback((e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) {
      return;
    }
    const target = e.target;
    if (target instanceof Element && target.closest(".pan-zoom-image-viewer-toolbar")) {
      return;
    }
    e.currentTarget.setPointerCapture(e.pointerId);
    dragRef.current = { pointerId: e.pointerId, lastX: e.clientX, lastY: e.clientY };
  }, []);

  const onPointerMove = useCallback((e: React.PointerEvent<HTMLDivElement>) => {
    const d = dragRef.current;
    if (!d || d.pointerId !== e.pointerId) {
      return;
    }
    const dx = e.clientX - d.lastX;
    const dy = e.clientY - d.lastY;
    d.lastX = e.clientX;
    d.lastY = e.clientY;
    dispatch({ type: "pan", dx, dy });
  }, []);

  const endDrag = useCallback((e: React.PointerEvent<HTMLDivElement>) => {
    const d = dragRef.current;
    if (d && d.pointerId === e.pointerId) {
      dragRef.current = null;
      try {
        e.currentTarget.releasePointerCapture(e.pointerId);
      } catch {
        // ignore
      }
      dispatch({ type: "snapTranslate" });
    }
  }, []);

  const onDoubleClick = useCallback(
    (e: React.MouseEvent<HTMLDivElement>) => {
      const target = e.target;
      if (target instanceof Element && target.closest(".pan-zoom-image-viewer-toolbar")) {
        return;
      }
      measureAndFit();
    },
    [measureAndFit]
  );

  const toolbarFit = useCallback(() => {
    const el = viewportRef.current;
    const { w: nw, h: nh } = naturalRef.current;
    if (!el || nw <= 0) {
      return;
    }
    const dpiLinear = getClipImageDpiCompensationLinear();
    dispatch({
      type: "fit",
      cw: el.clientWidth,
      ch: el.clientHeight,
      nw,
      nh,
      dpiLinear
    });
  }, []);

  const toolbar100 = useCallback(() => {
    const el = viewportRef.current;
    const { w: nw, h: nh } = naturalRef.current;
    if (!el || nw <= 0) {
      return;
    }
    const dpiLinear = getClipImageDpiCompensationLinear();
    dispatch({
      type: "oneToOne",
      cw: el.clientWidth,
      ch: el.clientHeight,
      nw,
      nh,
      dpiLinear
    });
  }, []);

  const toolbarZoom = useCallback((factor: number) => {
    const el = viewportRef.current;
    if (!el) {
      return;
    }
    const dpiLinear = getClipImageDpiCompensationLinear();
    dispatch({
      type: "zoomButton",
      cw: el.clientWidth,
      ch: el.clientHeight,
      factor,
      dpiLinear
    });
  }, []);

  const dpiImgZoomStyle = getClipImageDpiCompensationZoomStyle();
  const pct = getPanZoomDisplayedPercent(state.scale);

  return (
    <div className="pan-zoom-image-viewer">
      <div
        ref={viewportRef}
        className="pan-zoom-image-viewer-viewport"
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={endDrag}
        onPointerCancel={endDrag}
        onDoubleClick={onDoubleClick}
      >
        <div
          className={layoutReveal ? "pan-zoom-image-viewer-layer is-layout-ready" : "pan-zoom-image-viewer-layer"}
          style={{
            transform: `translate(${state.tx}px, ${state.ty}px) scale(${state.scale})`,
            transformOrigin: "0 0"
          }}
        >
          <img
            className="pan-zoom-image-viewer-img"
            src={src}
            alt={alt}
            draggable={false}
            onLoad={onImgLoad}
            style={{ ...(dpiImgZoomStyle ?? {}) }}
          />
        </div>
        <div className="pan-zoom-image-viewer-toolbar" role="toolbar" aria-label={toolbarAriaLabel}>
          <button type="button" className="pan-zoom-image-viewer-tool" onClick={toolbarFit}>
            {labels.fit}
          </button>
          <button type="button" className="pan-zoom-image-viewer-tool" onClick={toolbar100}>
            {labels.oneToOne}
          </button>
          <button
            type="button"
            className="pan-zoom-image-viewer-tool"
            onClick={() => toolbarZoom(1 / 1.2)}
            aria-label="Zoom out"
          >
            −
          </button>
          <span className="pan-zoom-image-viewer-pct" aria-live="polite">
            {pct}%
          </span>
          <button
            type="button"
            className="pan-zoom-image-viewer-tool"
            onClick={() => toolbarZoom(1.2)}
            aria-label="Zoom in"
          >
            +
          </button>
        </div>
      </div>
      {hintText !== null ? <p className="pan-zoom-image-viewer-hint">{hintText}</p> : null}
    </div>
  );
}
