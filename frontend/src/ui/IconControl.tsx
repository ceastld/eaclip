import { useEffect, useMemo, useState } from "react";
import { clipApi } from "../core/apiClient";
import type { FaVectorDto } from "../core/apiClient";
import { parseFavorIconSpec } from "../core/favorIconSpec";
import { getCachedIconObjectUrl, getFaVectorCached, isDarkIconArt } from "../core/iconLoadCache";
import {
  faSpecHasCustomFill,
  parseFaSpecFill,
  resolveEmbeddedFaGlyph,
  resolveKindFaGlyph,
  tryResolveEmbeddedFaGlyph
} from "../core/panelFaGlyphs";
import { normalizeClipSourceProcessExeName } from "../core/clipProcessName";
import { ClipListItemFaIcon } from "./clipListItemFaIcons";

export interface IconControlProps {
  /** Resolved favor/clip icon spec (fa:, icon:, path, url:, text:, etc.). */
  file?: string;
  /** Fallback when <c>file</c> is empty — clip/favor kind name (e.g. Text, File). */
  kind?: string;
  /** Process image name (`notepad` or `notepad.exe`); icon URL uses server-side exe path map. */
  proc?: string;
  /** @deprecated Use `file` instead. */
  filePath?: string;
  size?: number;
}

function FaVectorIcon({
  vector,
  size,
  useThemeForeground
}: {
  vector: FaVectorDto;
  size: number;
  /** When true, ignore API default gray fill and follow CSS `color` (theme). */
  useThemeForeground: boolean;
}): JSX.Element {
  const width = vector.width > 0 ? vector.width : 512;
  const height = vector.height > 0 ? vector.height : 512;
  const pathFill = useThemeForeground ? "currentColor" : vector.fill || "currentColor";
  return (
    <svg
      className="file-icon file-icon--vector"
      width={size}
      height={size}
      viewBox={`0 0 ${width} ${height}`}
      aria-hidden="true"
      focusable="false"
      fill="currentColor"
    >
      <path d={vector.path} fill={pathFill} />
    </svg>
  );
}

function KindFaFallback({
  faSpec,
  kind,
  size
}: {
  faSpec?: string;
  kind?: string;
  size: number;
}): JSX.Element {
  const glyph = resolveEmbeddedFaGlyph(faSpec, kind);
  const fill = parseFaSpecFill(faSpec) ?? undefined;
  return <ClipListItemFaIcon className="file-icon" glyph={glyph} size={size} fill={fill} />;
}

/** Raster icon via shared blob cache (dedupes concurrent + remount fetches). */
function CachedRasterIcon({
  src,
  size,
  onFailed,
  detectDarkArt = false
}: {
  src: string;
  size: number;
  onFailed: () => void;
  /** Process icons: mark near-black artwork so the dark theme can plate it. */
  detectDarkArt?: boolean;
}): JSX.Element {
  const [objectUrl, setObjectUrl] = useState<string | null>(null);
  const [darkArt, setDarkArt] = useState(false);

  useEffect(() => {
    let disposed = false;
    setObjectUrl(null);
    setDarkArt(false);
    void getCachedIconObjectUrl(src)
      .then((url) => {
        if (!disposed) {
          setObjectUrl(url);
        }
        return detectDarkArt ? isDarkIconArt(url) : false;
      })
      .then((dark) => {
        if (!disposed) {
          setDarkArt(dark);
        }
      })
      .catch(() => {
        if (!disposed) {
          onFailed();
        }
      });
    return () => {
      disposed = true;
    };
  }, [detectDarkArt, onFailed, src]);

  if (!objectUrl) {
    return (
      <span
        className="file-icon file-icon--loading"
        style={{ width: size, height: size, minWidth: size }}
        aria-hidden="true"
      />
    );
  }

  return (
    <img
      className={darkArt ? "file-icon file-icon--dark-art" : "file-icon"}
      src={objectUrl}
      alt=""
      width={size}
      height={size}
      onError={onFailed}
    />
  );
}

export function IconControl({ file, kind, proc, filePath, size = 16 }: IconControlProps): JSX.Element {
  const procInput = proc?.trim() ?? "";
  const parsed = useMemo(
    () => parseFavorIconSpec(file ?? filePath, kind),
    [file, filePath, kind]
  );

  /** Only a name present in the FE FA cache — never kind/file fallback (those must not skip API). */
  const embeddedGlyph = useMemo(() => {
    if (parsed.mode !== "fa") {
      return null;
    }
    return tryResolveEmbeddedFaGlyph(parsed.faSpec);
  }, [parsed.faSpec, parsed.mode]);

  const embeddedFill = useMemo(
    () => (parsed.mode === "fa" ? parseFaSpecFill(parsed.faSpec) : null),
    [parsed.faSpec, parsed.mode]
  );

  const [failed, setFailed] = useState(false);
  const [faVector, setFaVector] = useState<FaVectorDto | null>(null);

  const markFailed = useMemo(() => () => setFailed(true), []);

  useEffect(() => {
    setFailed(false);
  }, [parsed, procInput]);

  useEffect(() => {
    let disposed = false;

    // Known embedded glyph: skip network. Unknown fa: must hit fa-vector (ClipHost / NuGet may still have it).
    if (parsed.mode !== "fa" || !parsed.faSpec || embeddedGlyph) {
      setFaVector(null);
      return () => {
        disposed = true;
      };
    }

    void (async () => {
      try {
        const vector = await getFaVectorCached(parsed.faSpec!);
        if (!disposed) {
          setFaVector(vector);
        }
      } catch {
        if (!disposed) {
          setFaVector(null);
          setFailed(true);
        }
      }
    })();

    return () => {
      disposed = true;
    };
  }, [embeddedGlyph, parsed.faSpec, parsed.mode]);

  if (procInput) {
    if (failed) {
      const label = normalizeClipSourceProcessExeName(procInput);
      return (
        <span className="proc-icon-fallback" title={label || undefined} aria-label={label || "process"}>
          {label || "—"}
        </span>
      );
    }

    return (
      <CachedRasterIcon
        src={clipApi.fileIconUrl(undefined, procInput)}
        size={size}
        onFailed={markFailed}
        detectDarkArt
      />
    );
  }

  if (parsed.mode === "fa") {
    const useThemeForeground = !faSpecHasCustomFill(parsed.faSpec);
    if (embeddedGlyph) {
      return (
        <ClipListItemFaIcon
          className="file-icon"
          glyph={embeddedGlyph}
          size={size}
          fill={embeddedFill && !useThemeForeground ? embeddedFill : undefined}
        />
      );
    }
    if (faVector) {
      return <FaVectorIcon vector={faVector} size={size} useThemeForeground={useThemeForeground} />;
    }
    if (failed || !parsed.faSpec) {
      return <KindFaFallback faSpec={parsed.faSpec} kind={kind} size={size} />;
    }
    return (
      <span
        className="file-icon file-icon--loading"
        style={{ width: size, height: size, minWidth: size }}
        aria-hidden="true"
      />
    );
  }

  if (parsed.mode === "none") {
    return <KindFaFallback kind={kind} size={size} />;
  }

  if (parsed.mode === "url" && parsed.url) {
    if (failed) {
      return <KindFaFallback kind={kind} size={size} />;
    }

    return <CachedRasterIcon src={parsed.url} size={size} onFailed={markFailed} />;
  }

  if (parsed.mode === "shell" && parsed.shellSpec) {
    if (failed) {
      return <KindFaFallback kind={kind} size={size} />;
    }

    return (
      <CachedRasterIcon
        src={clipApi.fileIconUrl(undefined, undefined, parsed.shellSpec)}
        size={size}
        onFailed={markFailed}
      />
    );
  }

  return <ClipListItemFaIcon className="file-icon" glyph={resolveKindFaGlyph(kind)} size={size} />;
}
