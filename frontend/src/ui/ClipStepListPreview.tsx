import type { QuickerActionStepsPresentationDto, QuickerStepLineDto } from "../core/apiClient";
import { IconControl } from "./IconControl";

export type ClipStepListPreviewProps = {
  presentation: QuickerActionStepsPresentationDto;
  /** Compact list/toast layout (legacy ClipWindow StepClipItem template). */
  compact?: boolean;
  className?: string;
};

function lineTitle(line: QuickerStepLineDto): string {
  return line.title?.trim() || line.displayText?.trim() || "—";
}

function lineSuffix(line: QuickerStepLineDto): string {
  const suffix = line.summarySuffix?.trim() ?? "";
  if (suffix) {
    return suffix;
  }

  const summary = line.summary?.trim() ?? "";
  const title = line.title?.trim() ?? "";
  if (!summary || summary === title) {
    return "";
  }

  return `: ${summary}`;
}

/** Legacy-inspired structured step preview: icon + title + suffix, stats badge. */
export function ClipStepListPreview(props: ClipStepListPreviewProps): JSX.Element {
  const { presentation, compact = true, className } = props;
  const lines = presentation.previewLines ?? [];
  const stats = presentation.statsLabel?.trim() ?? "";

  return (
    <div
      className={["clip-step-list-preview", compact ? "clip-step-list-preview--compact" : "", className]
        .filter(Boolean)
        .join(" ")}
      aria-label="步骤预览"
      title={presentation.previewText || undefined}
    >
      {lines.length > 0 ? (
        <ul className="clip-step-list-preview__lines">
          {lines.map((line, index) => {
            const title = lineTitle(line);
            const suffix = lineSuffix(line);
            return (
              <li
                key={`${title}-${index}`}
                className={line.disabled ? "is-disabled" : undefined}
                title={line.displayText || `${title}${suffix}`}
              >
                <IconControl
                  file={line.icon || presentation.primaryIcon || undefined}
                  kind="StepClipItem"
                  size={14}
                />
                <span className="clip-step-list-preview__text">
                  <span className="clip-step-list-preview__title">{title}</span>
                  {suffix ? <span className="clip-step-list-preview__suffix">{suffix}</span> : null}
                </span>
              </li>
            );
          })}
        </ul>
      ) : presentation.previewText ? (
        <pre className="clip-step-list-preview__fallback">{presentation.previewText}</pre>
      ) : (
        <span className="clip-step-list-preview__empty">Quicker 步骤</span>
      )}
      {stats ? <span className="clip-step-list-preview__stats">{stats}</span> : null}
    </div>
  );
}

export function hasStepPresentationContent(
  presentation: QuickerActionStepsPresentationDto | null | undefined
): boolean {
  if (!presentation) {
    return false;
  }

  return (
    (presentation.previewLines?.length ?? 0) > 0 ||
    Boolean(presentation.previewText?.trim()) ||
    Boolean(presentation.statsLabel?.trim())
  );
}
