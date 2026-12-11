import { NextIcon, type NextIconName } from "./GpuiAlignmentNextStage";
import "./GpuiEditorProperties.css";

export type GpuiEditorPropertyGroup = {
  label: string;
  rows: Array<{ label: string; value: string; mono?: boolean }>;
};

export type GpuiEditorPropertiesProps = {
  kindLabel: string;
  icon: NextIconName;
  summary: string;
  groups: GpuiEditorPropertyGroup[];
};

function PropertyRows({ rows }: Pick<GpuiEditorPropertyGroup, "rows">): JSX.Element {
  return <dl className="gpui-editor-properties-rows">
    {rows.map((row, index) => {
      const empty = !row.value.trim();
      return <div className="gpui-editor-properties-row" key={`${row.label}-${index}`}>
        <dt className="gpui-editor-properties-label">{row.label}</dt>
        <dd className={`gpui-editor-properties-value${row.mono ? " gpui-editor-properties-value--mono" : ""}${empty ? " gpui-editor-properties-value--empty" : ""}`}
          dir="auto">{empty ? "未提供" : row.value}</dd>
      </div>;
    })}
  </dl>;
}

/** Presentation only: property values never alter the item or its draft. */
export function GpuiEditorProperties({
  kindLabel, icon, summary, groups
}: GpuiEditorPropertiesProps): JSX.Element {
  return <div className="gpui-editor-properties-page" aria-label="条目属性">
    <div className="gpui-editor-properties-overview">
      <span className="gpui-editor-properties-icon"><NextIcon name={icon} /></span>
      <div className="gpui-editor-properties-overview-text">
        <strong className="gpui-editor-properties-kind">{kindLabel}</strong>
        <p className="gpui-editor-properties-description">{summary}</p>
      </div>
    </div>
    {groups.map((group, index) => group.label === "标识" ?
      <details className="gpui-editor-properties-card gpui-editor-properties-disclosure" key={`${group.label}-${index}`}>
        <summary className="gpui-editor-properties-summary">
          <span>{group.label}</span>
          <span className="gpui-editor-properties-chevron"><NextIcon name="chevron-right" /></span>
        </summary>
        <PropertyRows rows={group.rows} />
      </details> :
      <section className="gpui-editor-properties-card" aria-label={group.label} key={`${group.label}-${index}`}>
        <h3 className="gpui-editor-properties-heading">{group.label}</h3>
        <PropertyRows rows={group.rows} />
      </section>)}
  </div>;
}
