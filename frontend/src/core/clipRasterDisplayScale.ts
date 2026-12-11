/**
 * Scale factor for mapping clip image decoded dimensions to CSS layout pixels (list thumb, badge, hover).
 *
 * Why not only `window.devicePixelRatio`?
 * - In **WebView2** (embedded in WPF), `devicePixelRatio` often stays **1** while Windows display scaling
 *   is 125%/150%, so JS never sees the real scale unless the host passes it. See WebView2 DPI / monitor-scale
 *   discussions: https://github.com/MicrosoftEdge/WebView2Feedback/issues/4826 ,
 *   https://github.com/MicrosoftEdge/WebView2Feedback/issues/3699
 * - **RasterizationScale** is a separate knob on the native side:
 *   https://learn.microsoft.com/en-us/dotnet/api/microsoft.web.webview2.core.corewebview2controller.rasterizationscale
 *
 * `naturalWidth` / `naturalHeight` (MDN): intrinsic size in **CSS pixels**, density-corrected when metadata exists.
 * Unscaled PNGs from clipboard often match raw pixel counts; when the bitmap encodes physical screen pixels,
 * dividing by the effective layout scale aligns list layout with “logical” size on scaled Windows.
 * https://developer.mozilla.org/en-US/docs/Web/API/HTMLImageElement/naturalWidth
 *
 * ClipHost boot script sets `window.__INTELLITOOLS_HOST_PIXELS_PER_DIP` from WPF
 * `VisualTreeHelper.GetDpi(webView).PixelsPerDip` (same notion as display % in Windows Settings).
 *
 * Sharpness: use integer `aspect-ratio` + `image-rendering: auto` for photos; avoid `crisp-edges` on photos
 * (meant for pixel art, often worsens bilinear scaling at 125% DPI). See MDN `image-rendering`.
 *
 * DPI compensation zoom: at 125% display scaling, applying CSS `zoom: 80%` (100/125) on the `<img>`
 * counteracts the effective enlargement so bitmap pixels map closer to physical pixels (Chromium/WebView2).
 * Non-standard `zoom` is supported in Edge/WebView2; omit when scale is 1.
 */
export function getRasterDisplayLayoutScale(): number {
  if (typeof window === "undefined") {
    return 1;
  }
  const w = window as unknown as { __INTELLITOOLS_HOST_PIXELS_PER_DIP?: number };
  const hostRaw = w.__INTELLITOOLS_HOST_PIXELS_PER_DIP;
  const host =
    typeof hostRaw === "number" && Number.isFinite(hostRaw) && hostRaw > 0 ? Math.max(1, hostRaw) : 1;
  const dpr = Math.max(1, window.devicePixelRatio || 1);
  return Math.max(dpr, host);
}

/** e.g. 1.25 → 80 (%), 1.5 → 66.666… — pass to CSS `zoom`. */
export function getClipImageDpiCompensationZoomPercent(): number | undefined {
  const s = getRasterDisplayLayoutScale();
  if (s <= 1.0005) {
    return undefined;
  }
  return 100 / s;
}

export function getClipImageDpiCompensationZoomStyle(): { zoom: string } | undefined {
  const pct = getClipImageDpiCompensationZoomPercent();
  if (pct === undefined) {
    return undefined;
  }
  const rounded = Math.round(pct * 10000) / 10000;
  return { zoom: `${rounded}%` };
}

/**
 * Linear factor from CSS `zoom` on the image (e.g. 0.8 when host layout scale is 125%).
 * Multiply with wrapper `transform: scale(...)` to get effective visual zoom vs. natural size.
 */
export function getClipImageDpiCompensationLinear(): number {
  const pct = getClipImageDpiCompensationZoomPercent();
  if (pct === undefined) {
    return 1;
  }
  return Math.max(0.01, Math.min(1, pct / 100));
}

/** Toolbar percentage: visual scale = internalTransformScale * {@link getClipImageDpiCompensationLinear}. */
export function getPanZoomDisplayedPercent(internalTransformScale: number): number {
  const z = getClipImageDpiCompensationLinear();
  return Math.round(internalTransformScale * z * 100);
}

/**
 * Snap `translate(...)` values (CSS px) to the physical pixel grid using the same effective scale as
 * {@link getRasterDisplayLayoutScale} (WebView2 host PixelsPerDip when DPR stays 1).
 */
export function snapPanZoomTranslateCssToDevicePixel(tx: number, ty: number): { tx: number; ty: number } {
  const r = getRasterDisplayLayoutScale();
  if (!Number.isFinite(r) || r <= 0) {
    return { tx, ty };
  }
  const snap = (v: number): number => Math.round(v * r) / r;
  return { tx: snap(tx), ty: snap(ty) };
}

/** Snap a CSS layout length to the physical pixel grid (reduces subpixel blur at 125%/150% host scale). */
export function snapClipRasterLayoutCssPx(value: number): number {
  const r = getRasterDisplayLayoutScale();
  if (!Number.isFinite(r) || r <= 0 || !Number.isFinite(value)) {
    return value;
  }
  return Math.round(value * r) / r;
}

/** List / hover preview layout box from decoded natural dimensions, capped on height. */
export function computeClipRasterImageDisplaySize(
  naturalWidth: number,
  naturalHeight: number,
  maxLayoutHeightPx: number
): { dispW: number; dispH: number } {
  if (!naturalWidth || !naturalHeight || maxLayoutHeightPx <= 0) {
    return { dispW: naturalWidth, dispH: naturalHeight };
  }

  let dispW = naturalWidth;
  let dispH = naturalHeight;
  if (dispH > maxLayoutHeightPx) {
    dispH = maxLayoutHeightPx;
    dispW = Math.max(1, Math.round((naturalWidth * maxLayoutHeightPx) / naturalHeight));
  }

  return {
    dispW: snapClipRasterLayoutCssPx(dispW),
    dispH: snapClipRasterLayoutCssPx(dispH)
  };
}
