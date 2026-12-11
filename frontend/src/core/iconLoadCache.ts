import { clipApi, type FaVectorDto } from "./apiClient";
import { isDarkIconArtRgba } from "./iconDarkArt";

/**
 * Session-scoped icon caches: identical fa: / file-icon URLs share one network trip.
 * Blob object URLs keep shell icons in memory so remounts skip /clip/file-icon entirely.
 */

const faVectorCache = new Map<string, Promise<FaVectorDto>>();
const objectUrlCache = new Map<string, Promise<string>>();
const darkArtCache = new Map<string, Promise<boolean>>();

function normalizeFaKey(spec: string): string {
  return spec.trim().toLowerCase();
}

export function getFaVectorCached(spec: string): Promise<FaVectorDto> {
  const key = normalizeFaKey(spec);
  let pending = faVectorCache.get(key);
  if (!pending) {
    pending = clipApi.faVector(spec).catch((err) => {
      faVectorCache.delete(key);
      throw err;
    });
    faVectorCache.set(key, pending);
  }
  return pending;
}

/**
 * Fetch an icon URL once and return a blob: object URL (shared across IconControl mounts).
 * HTTP Cache-Control alone is not enough when the server used to send no-cache.
 */
export function getCachedIconObjectUrl(src: string): Promise<string> {
  const key = src.trim();
  let pending = objectUrlCache.get(key);
  if (!pending) {
    pending = (async () => {
      const response = await fetch(key);
      if (!response.ok) {
        throw new Error(`Icon HTTP ${response.status}`);
      }
      const blob = await response.blob();
      return URL.createObjectURL(blob);
    })().catch((err) => {
      objectUrlCache.delete(key);
      throw err;
    });
    objectUrlCache.set(key, pending);
  }
  return pending;
}

/**
 * Whether a cached raster icon is transparent, near-black monochrome artwork
 * that vanishes on a dark surface. Matches GPUI `icon_is_dark`; icons with an
 * opaque background, colorful artwork or a bright subject keep their original art.
 */
export function isDarkIconArt(objectUrl: string): Promise<boolean> {
  let pending = darkArtCache.get(objectUrl);
  if (!pending) {
    pending = new Promise<boolean>((resolve) => {
      const image = new Image();
      image.onload = () => {
        try {
          const width = image.naturalWidth;
          const height = image.naturalHeight;
          const canvas = document.createElement("canvas");
          canvas.width = width;
          canvas.height = height;
          const context = canvas.getContext("2d");
          if (!context || width === 0 || height === 0) {
            resolve(false);
            return;
          }
          context.drawImage(image, 0, 0);
          const data = context.getImageData(0, 0, width, height).data;
          resolve(isDarkIconArtRgba(data));
        } catch {
          resolve(false);
        }
      };
      image.onerror = () => resolve(false);
      image.src = objectUrl;
    });
    darkArtCache.set(objectUrl, pending);
  }
  return pending;
}
