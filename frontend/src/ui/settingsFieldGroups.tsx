import type { JSX } from "react";
import type { ConfigFormFieldDto } from "../core/apiClient";

/** Default group label when metadata has no Category. */
export const DEFAULT_SETTINGS_GROUP = "常规";

export function normalizeSettingsGroup(group: string | undefined | null): string {
  const trimmed = String(group ?? "").trim();
  return trimmed || DEFAULT_SETTINGS_GROUP;
}

export function groupFieldsBySettingsGroup(
  fields: readonly ConfigFormFieldDto[]
): [string, ConfigFormFieldDto[]][] {
  const sorted = [...fields].sort(compareSettingsFields);
  const map = new Map<string, ConfigFormFieldDto[]>();
  for (const field of sorted) {
    const group = normalizeSettingsGroup(field.group);
    const bucket = map.get(group);
    if (bucket) {
      bucket.push(field);
    } else {
      map.set(group, [field]);
    }
  }
  return [...map.entries()];
}

/** Preserve the schema's numeric order, including the first field of each group. */
export function compareSettingsFields(a: ConfigFormFieldDto, b: ConfigFormFieldDto): number {
  return a.order - b.order || normalizeSettingsGroup(a.group).localeCompare(normalizeSettingsGroup(b.group), "zh-CN");
}

export function shouldShowSettingsGroupHeading(
  group: string,
  allGroups: readonly string[]
): boolean {
  if (allGroups.length > 1) {
    return true;
  }
  return group !== DEFAULT_SETTINGS_GROUP;
}

type SettingsFieldGroupListProps<TField> = {
  groups: [string, TField[]][];
  groupKeyPrefix?: string;
  renderField: (field: TField) => JSX.Element;
  sortFields?: (a: TField, b: TField) => number;
};

export function SettingsFieldGroupList<TField>(props: SettingsFieldGroupListProps<TField>): JSX.Element {
  const { groups, groupKeyPrefix = "", renderField, sortFields } = props;
  const groupNames = groups.map(([name]) => name);

  return (
    <>
      {groups.map(([group, groupFields]) => {
        const ordered = sortFields ? [...groupFields].sort(sortFields) : groupFields;
        const showHeading = shouldShowSettingsGroupHeading(group, groupNames);
        return (
          <section key={`${groupKeyPrefix}${group}`} className="settings-browse-group">
            {showHeading ? <h3 className="settings-group-heading">{group}</h3> : null}
            <div className="settings-flow-list">{ordered.map((field) => renderField(field))}</div>
          </section>
        );
      })}
    </>
  );
}
