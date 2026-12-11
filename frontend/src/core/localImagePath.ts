import { looksLikeSingleLineProbedLocalPath } from "./localPathProbe";

/** Extensions aligned with ClipHost `WindowBackgroundImagePaths.SupportedExtensions`. */
const localImageExtensionRe = /\.(png|jpe?g|gif|bmp|webp)$/i;

/**
 * http(s)/file/data/blob URIs are not Windows paths.
 * Drive letters (`C:\a.png`) must stay valid — only treat `scheme://` (or data/blob) as URIs.
 */
function hasNonFilePathUriScheme(value: string): boolean {
  if (/^[a-zA-Z][a-zA-Z0-9+.-]*:\/\//.test(value)) {
    return true;
  }
  return /^(data|blob):/i.test(value);
}

/** True when the path basename looks like a supported local raster image file. */
export function isLocalImageFilePath(path: string): boolean {
  const trimmed = path.trim();
  if (!trimmed) {
    return false;
  }
  if (hasNonFilePathUriScheme(trimmed)) {
    return false;
  }
  const base = trimmed.split(/[\\/]/).pop() ?? trimmed;
  return localImageExtensionRe.test(base);
}

/** Text clip whose first line is a Windows/UNC path to a local raster image (not an http image-bed URL). */
export function isTextLineLocalImagePath(line: string): boolean {
  return looksLikeSingleLineProbedLocalPath(line) && isLocalImageFilePath(line);
}
