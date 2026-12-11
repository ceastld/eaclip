import type { ConfigFormFieldDto } from "../core/apiClient";

export type EnumSelectionItem = {
  key: string;
  name: string;
  des: string;
};

export function normalizeEnumSelectionItems(field: ConfigFormFieldDto): EnumSelectionItem[] {
  const rawField = field as ConfigFormFieldDto & {
    selectionitems?: unknown;
    selectionitem?: unknown;
  };

  const candidate =
    field.selectionItems
    ?? rawField.selectionitems
    ?? rawField.selectionitem;

  if (Array.isArray(candidate) && candidate.length > 0) {
    return candidate
      .map((item) => {
        const raw = item as { key?: unknown; name?: unknown; des?: unknown };
        const key = String(raw.key ?? "").trim();
        if (!key) {
          return null;
        }

        return {
          key,
          name: String(raw.name ?? key),
          des: String(raw.des ?? "")
        };
      })
      .filter((x): x is EnumSelectionItem => x !== null);
  }

  return (field.options ?? [])
    .map((opt) => String(opt ?? "").trim())
    .filter(Boolean)
    .map((opt) => ({
      key: opt,
      name: opt,
      des: ""
    }));
}
