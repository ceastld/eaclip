import type { ConfigFormFieldDto } from "../core/apiClient";
import { DEFAULT_SETTINGS_GROUP, normalizeSettingsGroup } from "./settingsFieldGroups";

/** Server catalog id for super-panel config (SettingsFormFacade: panel / PanelConfig). */
export const PANEL_SETTINGS_CONFIG_ID = "panel";

/** Global config groups surfaced inside super-panel embedded settings. */
export const PANEL_HOST_EMBED_GLOBAL_GROUPS = new Set(["外观", "系统"]);

export type PanelHostEmbedFieldRow = {
  configId: string;
  configLabel: string;
  field: ConfigFormFieldDto;
};

const PANEL_HOST_EMBED_GROUP_ORDER: readonly string[] = ["触发", "外观", "系统", DEFAULT_SETTINGS_GROUP];

function panelHostEmbedGroupRank(group: string): number {
  const index = PANEL_HOST_EMBED_GROUP_ORDER.indexOf(group);
  return index >= 0 ? index : 999;
}

function panelHostEmbedConfigRank(configId: string): number {
  return configId === PANEL_SETTINGS_CONFIG_ID ? 0 : 1;
}

export function collectPanelHostEmbedFieldRows(
  formsByConfigId: Readonly<Record<string, { configId: string; configLabel: string; fields: ConfigFormFieldDto[] }>>
): PanelHostEmbedFieldRow[] {
  const rows: PanelHostEmbedFieldRow[] = [];

  const panelEntry = formsByConfigId[PANEL_SETTINGS_CONFIG_ID];
  if (panelEntry) {
    for (const field of panelEntry.fields) {
      rows.push({
        configId: panelEntry.configId,
        configLabel: panelEntry.configLabel,
        field
      });
    }
  }

  const globalEntry = formsByConfigId.global;
  if (globalEntry) {
    for (const field of globalEntry.fields) {
      if (PANEL_HOST_EMBED_GLOBAL_GROUPS.has(normalizeSettingsGroup(field.group))) {
        rows.push({
          configId: globalEntry.configId,
          configLabel: globalEntry.configLabel,
          field
        });
      }
    }
  }

  return rows;
}

export function groupPanelHostEmbedFieldRows(rows: readonly PanelHostEmbedFieldRow[]): [string, PanelHostEmbedFieldRow[]][] {
  const sorted = [...rows].sort((a, b) => {
    const ga = normalizeSettingsGroup(a.field.group);
    const gb = normalizeSettingsGroup(b.field.group);
    const groupCmp = panelHostEmbedGroupRank(ga) - panelHostEmbedGroupRank(gb);
    if (groupCmp !== 0) {
      return groupCmp;
    }

    const configCmp = panelHostEmbedConfigRank(a.configId) - panelHostEmbedConfigRank(b.configId);
    if (configCmp !== 0) {
      return configCmp;
    }

    return a.field.order - b.field.order;
  });

  const map = new Map<string, PanelHostEmbedFieldRow[]>();
  for (const row of sorted) {
    const group = normalizeSettingsGroup(row.field.group);
    const bucket = map.get(group);
    if (bucket) {
      bucket.push(row);
    } else {
      map.set(group, [row]);
    }
  }

  return [...map.entries()];
}
