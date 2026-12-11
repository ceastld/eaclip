import type { ConfigFormFieldDto } from "./apiClient";

/** Apply server normalization only to values not edited since this request. */
export function mergeSettingsSaveResponse(
  submitted: readonly ConfigFormFieldDto[],
  current: readonly ConfigFormFieldDto[],
  saved: readonly ConfigFormFieldDto[]
): { fields: ConfigFormFieldDto[]; persistedFields: ConfigFormFieldDto[]; hasNewerValues: boolean } {
  const submittedByKey = new Map(submitted.map((field) => [field.key, field]));
  const savedByKey = new Map(saved.map((field) => [field.key, field]));
  const applySaved = (field: ConfigFormFieldDto): ConfigFormFieldDto => {
    const next = savedByKey.get(field.key);
    if (!next || (field.value === next.value && field.label === next.label && field.description === next.description)) {
      return field;
    }
    return { ...field, ...next, value: next.value };
  };
  return {
    fields: current.map((field) => {
      const requested = submittedByKey.get(field.key);
      return requested && field.value === requested.value ? applySaved(field) : field;
    }),
    // Unsaved edits in another field or category are never acknowledged here.
    persistedFields: submitted.map(applySaved),
    hasNewerValues: current.some((field) => field.value !== submittedByKey.get(field.key)?.value)
  };
}
