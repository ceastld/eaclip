import type { FaIconGlyph } from "../ui/clipListItemFaIcons";
import {
  faLightBolt,
  faLightCalculator,
  faLightCode,
  faLightComment,
  faLightEdit,
  faLightFile,
  faLightFolder,
  faLightImage,
  faLightKeyboard,
  faLightLink,
  faLightListOl,
  faLightScroll,
  faLightText,
  faSolidCubes
} from "../ui/clipListItemFaIcons";

const GLYPH_BY_ICON_NAME: Readonly<Record<string, FaIconGlyph>> = {
  Light_Text: faLightText,
  Light_File: faLightFile,
  Light_Image: faLightImage,
  Light_Code: faLightCode,
  Light_Comment: faLightComment,
  Light_Link: faLightLink,
  Light_Folder: faLightFolder,
  Light_ListOl: faLightListOl,
  Light_Bolt: faLightBolt,
  Light_Scroll: faLightScroll,
  Light_Edit: faLightEdit,
  Light_Keyboard: faLightKeyboard,
  Light_Calculator: faLightCalculator,
  Solid_Cubes: faSolidCubes
};

const GLYPH_BY_KIND: Readonly<Record<string, FaIconGlyph>> = {
  Text: faLightText,
  File: faLightFile,
  Image: faLightImage,
  Html: faLightCode,
  QQRichText: faLightComment,
  Link: faLightLink,
  Cmd: faLightCode,
  Directory: faLightFolder,
  QuickerActionSteps: faLightListOl,
  StepClipItem: faLightListOl,
  QuickerAction: faLightBolt,
  Favorites: faLightFolder,
  FavoriteClipItem: faLightFolder,
  ActionClipItem: faLightBolt
};

export function parseFaIconName(faSpec?: string | null): string | null {
  if (!faSpec?.trim()) {
    return null;
  }
  let text = faSpec.trim();
  if (text.toLowerCase().startsWith("fa:")) {
    text = text.slice(3).trim();
  }
  const colon = text.indexOf(":");
  if (colon > 0) {
    text = text.slice(0, colon).trim();
  }
  return text.length > 0 ? text : null;
}

/** Color / semantic fill after `fa:Name:` (e.g. `#6aaded`), if present. */
export function parseFaSpecFill(faSpec?: string | null): string | null {
  if (!faSpec?.trim()) {
    return null;
  }
  let text = faSpec.trim();
  if (text.toLowerCase().startsWith("fa:")) {
    text = text.slice(3).trim();
  }
  const colon = text.indexOf(":");
  if (colon <= 0 || colon >= text.length - 1) {
    return null;
  }
  const fill = text.slice(colon + 1).trim();
  return fill.length > 0 ? fill : null;
}

export function faSpecHasCustomFill(faSpec?: string | null): boolean {
  return parseFaSpecFill(faSpec) !== null;
}

/** Exact embedded glyph for a known FA enum name; null if not in the FE cache. */
export function tryResolveEmbeddedFaGlyph(faSpec?: string | null): FaIconGlyph | null {
  const iconName = parseFaIconName(faSpec);
  if (!iconName) {
    return null;
  }
  return GLYPH_BY_ICON_NAME[iconName] ?? null;
}

export function resolveKindFaGlyph(kind?: string | null): FaIconGlyph {
  if (kind && GLYPH_BY_KIND[kind]) {
    return GLYPH_BY_KIND[kind];
  }
  return faLightFile;
}

/**
 * Resolve an FA glyph for display: named icon → kind → list (not bare file).
 * Prefer {@link tryResolveEmbeddedFaGlyph} when deciding whether to call fa-vector API.
 */
export function resolveEmbeddedFaGlyph(
  faSpec?: string | null,
  kind?: string | null
): FaIconGlyph {
  return tryResolveEmbeddedFaGlyph(faSpec) ?? resolveKindFaGlyph(kind);
}
