import "./SuperMenuCategoryPicker.css";

export const MENU_CATEGORIES = [
  { id: "window", label: "窗口", en: "Windows", icon: "all" },
  { id: "file", label: "文件", en: "Files", icon: "folder-open" },
  { id: "favor", label: "收藏", en: "Favorites", icon: "star" },
  { id: "bookmarks", label: "书签", en: "Bookmarks", icon: "list" },
  { id: "text", label: "文本", en: "Text", icon: "text" },
  { id: "clipboard", label: "剪贴板", en: "Clipboard", icon: "clipboard" }
] as const;
export type MenuCategoryId = typeof MENU_CATEGORIES[number]["id"];
export const ALL_CATEGORIES = MENU_CATEGORIES.map(({ id }) => id).join(",");

export function visibleMenuCategories(value: string) {
  const ids = value.split(",").map((id) => id.trim());
  const visible = MENU_CATEGORIES.filter(({ id }) => ids.includes(id));
  return visible.length ? visible : [...MENU_CATEGORIES];
}

export function SuperMenuCategoryPicker({ value, onChange, language = "zh", compact = false }: {
  value: string;
  onChange: (next: string) => void;
  language?: "zh" | "en";
  compact?: boolean;
}): JSX.Element {
  const visible = visibleMenuCategories(value);
  const en = language === "en";
  return <div className={`menu-category-picker${compact ? " is-compact" : ""}`} role="group" aria-label={en ? "Visible categories" : "显示的分类"}>
    {MENU_CATEGORIES.map((category) => {
      const checked = visible.includes(category);
      const last = checked && visible.length === 1;
      return <button type="button" key={category.id} aria-pressed={checked} aria-disabled={last}
        title={last ? (en ? "Keep at least one category" : "至少保留一个分类") : undefined}
        onMouseDown={compact ? (event) => event.preventDefault() : undefined}
        onClick={() => {
          if (!last) onChange(MENU_CATEGORIES.filter((item) => visible.includes(item) !== (item === category))
            .map((item) => item.id).join(","));
        }}>
        <span aria-hidden>{checked ? "✓" : ""}</span>{en ? category.en : category.label}
      </button>;
    })}
  </div>;
}
