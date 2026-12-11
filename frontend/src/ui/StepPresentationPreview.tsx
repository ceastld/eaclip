import { useEffect, useState } from "react";
import { clipApi, type QuickerActionStepsPresentationDto, type QuickerStepLineDto } from "../core/apiClient";
import { IconControl } from "./IconControl";

type StepPresentationPreviewProps = {
  readonly stepData: string;
  readonly initialPresentation?: QuickerActionStepsPresentationDto | null;
};

function hasDistinctSummary(line: QuickerStepLineDto): boolean {
  const summary = line.summary?.trim() ?? "";
  if (!summary) {
    return false;
  }

  const title = line.title?.trim() ?? "";
  return summary !== title;
}

function lineSuffix(line: QuickerStepLineDto): string {
  const suffix = line.summarySuffix?.trim() ?? "";
  if (suffix) {
    return suffix;
  }

  if (!hasDistinctSummary(line)) {
    return "";
  }

  return `: ${line.summary.trim()}`;
}

export function StepPresentationPreview({
  stepData,
  initialPresentation = null
}: StepPresentationPreviewProps) {
  const [presentation, setPresentation] = useState<QuickerActionStepsPresentationDto | null>(
    initialPresentation
  );
  const [loading, setLoading] = useState(false);

  useEffect(() => {
    if (!stepData.trim()) {
      setPresentation(null);
      return;
    }

    let cancelled = false;
    const timer = window.setTimeout(() => {
      setLoading(true);
      void clipApi
        .getQuickerStepsPresentation(stepData)
        .then((result) => {
          if (!cancelled) {
            setPresentation(result);
          }
        })
        .catch(() => {
          if (!cancelled) {
            setPresentation(null);
          }
        })
        .finally(() => {
          if (!cancelled) {
            setLoading(false);
          }
        });
    }, 350);

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [stepData]);

  if (!stepData.trim()) {
    return null;
  }

  const lines = presentation?.previewLines ?? [];
  const hasContent =
    Boolean(presentation?.statsLabel) || lines.length > 0 || Boolean(presentation?.previewText);

  if (!hasContent && !loading) {
    return (
      <p className="clip-item-editor-muted clip-item-editor-step-preview-empty">
        连接 Quicker 插件后可预览步骤图标与摘要。
      </p>
    );
  }

  return (
    <div className="clip-item-editor-step-preview" aria-label="步骤预览">
      {presentation?.statsLabel ? (
        <p className="clip-item-editor-step-preview-stats">{presentation.statsLabel}</p>
      ) : null}
      {lines.length > 0 ? (
        <ul className="clip-item-editor-step-preview-lines">
          {lines.map((line, index) => {
            const title = line.title?.trim() || line.displayText || "—";
            const suffix = lineSuffix(line);
            return (
              <li
                key={`${line.title}-${index}`}
                className={line.disabled ? "is-disabled" : undefined}
                title={line.displayText || `${title}${suffix}`}
              >
                <span className="clip-item-editor-step-preview-icon" aria-hidden="true">
                  <IconControl
                    file={line.icon || presentation?.primaryIcon || undefined}
                    kind="StepClipItem"
                    size={16}
                  />
                </span>
                <span className="clip-item-editor-step-preview-body">
                  <span className="clip-item-editor-step-preview-title">{title}</span>
                  {suffix ? (
                    <span className="clip-item-editor-step-preview-summary">{suffix}</span>
                  ) : null}
                </span>
              </li>
            );
          })}
        </ul>
      ) : presentation?.previewText ? (
        <pre className="clip-item-editor-step-preview-fallback">{presentation.previewText}</pre>
      ) : null}
      {loading ? <p className="clip-item-editor-muted">正在解析步骤…</p> : null}
    </div>
  );
}
