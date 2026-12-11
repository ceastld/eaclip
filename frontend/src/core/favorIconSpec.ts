/** Matches WPF IconControl FontAwesome pattern (optional fa: prefix). */
const FA_PATTERN =
  /^(?:fa:)?(?:(?:Light|Solid|Regular|Brands)_\w+)(?::[^:]+)?$/i;

export type FavorIconDisplayMode = "none" | "fa" | "shell" | "url";

export type ParsedFavorIconSpec = {
  mode: FavorIconDisplayMode;
  /** Full spec for faVector API (e.g. fa:Light_File). */
  faSpec?: string;
  /** Path/extension/module spec for /clip/file-icon?spec= */
  shellSpec?: string;
  /** Direct image URL (http/https or url: stripped). */
  url?: string;
};

/** Icons must exist in src/IntelliTools.IconPathData/IconSelection.txt (or embedded panel FA glyphs). */
const DEFAULT_KIND_FA: Readonly<Record<string, string>> = {
  Text: "fa:Light_Text",
  File: "fa:Light_File",
  Image: "fa:Light_Image",
  Html: "fa:Light_Code",
  QQRichText: "fa:Light_Comment",
  Link: "fa:Light_Link",
  Cmd: "fa:Light_Code",
  Directory: "fa:Light_Folder",
  QuickerActionSteps: "fa:Light_ListOl",
  StepClipItem: "fa:Light_ListOl",
  QuickerAction: "fa:Light_Bolt",
  Favorites: "fa:Light_Folder",
  FavoriteClipItem: "fa:Light_Folder",
  ActionClipItem: "fa:Light_Bolt"
};

function normalizeFaSpec(raw: string): string {
  const trimmed = raw.trim();
  return trimmed.toLowerCase().startsWith("fa:") ? trimmed : `fa:${trimmed}`;
}

function looksLikeBitmapUrl(value: string): boolean {
  if (/\.(png|jpe?g|bmp|gif|webp|ico)(\?|$)/i.test(value)) {
    return true;
  }
  return value.toLowerCase().includes("favicon/get/");
}

function looksLikeHttpUrl(value: string): boolean {
  return (
    value.startsWith("http://") ||
    value.startsWith("https://") ||
    value.startsWith("//")
  );
}

/**
 * Parse a favor display icon spec (same families as WPF IconControl).
 */
export function parseFavorIconSpec(
  rawIcon: string | undefined | null,
  kind?: string | null
): ParsedFavorIconSpec {
  const trimmed = String(rawIcon ?? "").trim();
  if (!trimmed) {
    const kindFa = kind ? DEFAULT_KIND_FA[kind] : undefined;
    if (kindFa) {
      return { mode: "fa", faSpec: kindFa };
    }
    return { mode: "none" };
  }

  if (FA_PATTERN.test(trimmed)) {
    return { mode: "fa", faSpec: normalizeFaSpec(trimmed) };
  }

  if (trimmed.toLowerCase().startsWith("text:")) {
    const kindFa =
      kind && DEFAULT_KIND_FA[kind] ? DEFAULT_KIND_FA[kind] : DEFAULT_KIND_FA.Text;
    return { mode: "fa", faSpec: kindFa };
  }

  let urlCandidate = trimmed;
  if (urlCandidate.toLowerCase().startsWith("url:")) {
    urlCandidate = urlCandidate.slice("url:".length).trim();
  }

  if (looksLikeHttpUrl(urlCandidate)) {
    const url = urlCandidate.startsWith("//") ? `https:${urlCandidate}` : urlCandidate;
    if (url.toLowerCase().endsWith(".svg") || looksLikeBitmapUrl(url)) {
      return { mode: "url", url };
    }
    return { mode: "url", url };
  }

  const shellSpec = trimmed.toLowerCase().startsWith("icon:")
    ? trimmed.slice("icon:".length).trim()
    : trimmed;

  return { mode: "shell", shellSpec };
}
