import layout from "../../../ui-design/settings-layout.json";

type Section = { title: string[]; hint?: string[]; keys: string[]; anchor?: string };
type Term = { label?: string[]; aliases?: string };

const sections: Record<string, Section[]> = layout.sections;
const pages: Record<string, string[]> = layout.pages;
const terms: Record<string, Term> = layout.terms;

export function settingsPageLabel(page: string, fallback: string, lang: number): string {
  return pages[page]?.[lang] ?? fallback;
}

export function settingsFieldLabel(key: string, fallback: string, lang: number): string {
  return terms[key]?.label?.[lang] ?? fallback;
}

export function matchesSettingsLayout(page: string, key: string, needle: string, lang: number): boolean {
  const section = sections[page]?.find((item) => item.keys.includes(key));
  return [pages[page]?.[lang], section?.title[lang], terms[key]?.label?.[lang], terms[key]?.aliases]
    .some((text) => text?.toLowerCase().includes(needle));
}

// Retain original field objects and the host's ordering for unknown keys.
export function settingsSections<T>(page: string, fields: readonly T[], key: (field: T) => string, lang: number) {
  const remaining = new Set(fields);
  const groups = (sections[page] ?? []).flatMap(({ title, hint, keys, anchor }) => {
    const items: T[] = [];
    for (const id of keys) {
      for (const field of remaining) {
        if (key(field) === id) {
          items.push(field);
          remaining.delete(field);
        }
      }
    }
    return items.length ? [{ title: title[lang], hint: hint?.[lang], anchor, items }] : [];
  });
  return { groups, remaining: [...remaining] };
}
