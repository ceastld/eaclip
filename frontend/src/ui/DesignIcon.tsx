/**
 * Shared in-house icons from `ui-design/assets`, the same SVG files GPUI renders.
 * Inlined (not <img>) so strokes follow CSS `color` for hover and danger states.
 */
const sources = import.meta.glob<string>("../../../ui-design/assets/*.svg", {
  query: "?raw",
  import: "default",
  eager: true
});

export type DesignIconName = "copy" | "paste" | "edit" | "pin-top" | "unpin-top" | "star" | "delete";

export function DesignIcon({ name, className }: { name: DesignIconName; className?: string }): JSX.Element {
  const svg = sources[`../../../ui-design/assets/${name}.svg`] ?? "";
  // Build-time repository asset, never user content.
  return <span className={className} aria-hidden="true" dangerouslySetInnerHTML={{ __html: svg }} />;
}
