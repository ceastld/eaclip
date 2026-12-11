import type { MouseEvent as ReactMouseEvent } from "react";

export type PanelNavChevronProps = {
  expanded: boolean;
  onToggle: (event: ReactMouseEvent<HTMLButtonElement>) => void;
  label: string;
};

/** VS Code–style twistie (chevron right / chevron down). */
export function PanelNavChevron(props: PanelNavChevronProps): JSX.Element {
  const { expanded, onToggle, label } = props;
  return (
    <button
      type="button"
      className={`panel-nav-chevron${expanded ? " is-expanded" : ""}`}
      aria-label={label}
      aria-expanded={expanded}
      onClick={onToggle}
    >
      <span className="panel-nav-chevron-icon" aria-hidden="true" />
    </button>
  );
}
