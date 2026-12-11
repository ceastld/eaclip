type Props = { page?: string; group: string; language: "zh" | "en" };

/** Keep every search result's page and group together, including after scrolling. */
export function SettingsPreviewGroupHeading({ page, group, language }: Props): JSX.Element {
  const category = page?.trim();
  const section = group.trim();
  const showPath = Boolean(category && section && category !== section);
  return <h2 className={category ? "settings-preview-search-heading" : undefined}>
    {showPath ? <><span className="settings-preview-search-page">{category}</span>
      <span className="settings-preview-search-separator">{language === "en" ? ": " : "："}</span>
      <span>{section}</span></> : category || section}
  </h2>;
}
