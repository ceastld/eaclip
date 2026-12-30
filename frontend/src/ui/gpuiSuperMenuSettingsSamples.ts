// Static settings samples from the Rust schemas. No host connection or writes.
import { ALL_CATEGORIES } from "./SuperMenuCategoryPicker";
export type SettingsCopy = readonly [string, string];

export type SuperMenuField = {
  id: string;
  label: SettingsCopy;
  description?: SettingsCopy;
  kind: "toggle" | "number" | "choice" | "text" | "categories";
  value: boolean | number | string;
  min?: number;
  max?: number;
  step?: number;
  options?: { value: string; label: SettingsCopy }[];
};

export type SuperMenuSection = {
  id: string;
  label: SettingsCopy;
  fields: SuperMenuField[];
  kind?: "file-menu" | "text-actions";
};

export const SUPER_MENU_SETTINGS_SECTIONS: SuperMenuSection[] = [
  {
    id: "general",
    label: ["常规", "General"],
    fields: [
      { id: "VisibleCategories", label: ["显示的分类", "Visible categories"], kind: "categories", value: ALL_CATEGORIES,
        description: ["选择分类栏和贴顶菜单中的标签，至少保留一项。隐藏不影响单独打开窗口、文件、收藏、书签、文本或剪贴板。",
          "Choose tabs for the bar and top-edge dock. Keep at least one. Hidden menus can still be opened directly."] },
      { id: "CategoryBarMode", label: ["分类栏", "Category bar"], kind: "choice", value: "auto",
        description: ["自动模式下，只有一项时隐藏分类栏，五项及以上只显示图标。可在这里重新开启分类。",
          "Auto hides the bar for one category and shows only icons for five or more. Restore categories here."],
        options: [{ value: "auto", label: ["自动", "Auto"] }, { value: "labels", label: ["图文", "Icons & text"] }, { value: "icons", label: ["仅图标", "Icons"] }] },
      {
        id: "MenuFontSize",
        label: ["字体大小", "Font size"],
        kind: "number",
        value: 12,
        min: 12,
        max: 30,
        step: 1
      },
      {
        id: "MenuMaxWidth",
        label: ["菜单最大宽度", "Max width"],
        kind: "number",
        value: 300,
        min: 300,
        max: 500,
        step: 10
      },
      {
        id: "ShowMenuLocation",
        label: ["显示菜单位置", "Menu position"],
        kind: "choice",
        value: "NA",
        options: [
          { value: "NA", label: ["自动，一般是上次位置", "Auto"] },
          { value: "CenterScreen", label: ["屏幕中心", "Center"] },
          { value: "MouseAround", label: ["鼠标周围", "Near cursor"] },
          { value: "MouseRightBottom", label: ["鼠标右下", "Below cursor"] }
        ]
      },
      { id: "TopEdgeDock", label: ["贴顶超级菜单", "Top-edge menu"], kind: "toggle", value: false },
      { id: "TopEdgeDockDelay", label: ["贴顶弹出延迟（毫秒）", "Top-edge delay (ms)"], kind: "number", value: 120, min: 0, max: 1000, step: 50 },
      {
        id: "MaxSingleLoadCount",
        label: ["子菜单加载条目", "Items per load"],
        description: [
          "子菜单首次显示条数；在子菜单内向下滚动滚轮时每次追加相同条数",
          "Items shown when a submenu opens. Scrolling down loads another batch of the same size."
        ],
        kind: "number",
        value: 15,
        min: 5,
        max: 50,
        step: 5
      },
      {
        id: "QuickLoadSubmenu",
        label: ["快速加载子菜单", "Load all submenu items"],
        description: [
          "开启后展开子菜单时一次性加载全部条目（条目很多时可能卡顿）",
          "Load every item when a submenu opens (large menus may be slow)."
        ],
        kind: "toggle",
        value: false
      }
    ]
  },
  {
    id: "items",
    label: ["收藏与书签", "Favorites & bookmarks"],
    fields: [
      { id: "ShowAdderMenuItem", label: ["显示「收藏选中内容」", "Show Save selection"], kind: "toggle", value: true },
      { id: "ShowBookMarksMenu", label: ["在收藏中显示书签", "Show bookmarks in Favorites"], kind: "toggle", value: false }
    ]
  },
  {
    id: "windows",
    label: ["窗口菜单", "Window menu"],
    fields: [
      { id: "ShowWindowMenuItem", label: ["显示窗口菜单", "Window menu"], kind: "toggle", value: true },
      { id: "ExpandWindowMenu", label: ["展开窗口菜单", "Expand windows"], kind: "toggle", value: true },
      { id: "Grouping", label: ["按进程分组", "Group by process"], kind: "toggle", value: false },
    ]
  },
  {
    id: "files",
    label: ["文件菜单", "File menu"],
    kind: "file-menu",
    fields: [
      { id: "PreferInternalBrowser", label: ["文件夹优先在自有浏览器打开", "Built-in folder browser"], kind: "toggle", value: false },
      { id: "ExpandOpenedFolder", label: ["展开已打开的文件夹", "Expand open folders"], kind: "toggle", value: true },
      { id: "ShowRecentFiles", label: ["显示「最近使用的文件」", "Show recent files"], kind: "toggle", value: true },
      { id: "ShowAddClipboardPath", label: ["显示「粘贴路径添加」", "Show Add path from clipboard"], kind: "toggle", value: true },
      {
        id: "FileSortType",
        label: ["排序方式", "Sort order"],
        kind: "choice",
        value: "NA",
        options: [
          { value: "NA", label: ["默认", "Default"] },
          { value: "name", label: ["名称", "Name"] },
          { value: "createTime", label: ["创建时间", "Created"] },
          { value: "accessTime", label: ["访问时间", "Accessed"] },
          { value: "editTime", label: ["编辑时间", "Modified"] }
        ]
      },
      {
        id: "ShowType",
        label: ["显示方式", "Display"],
        kind: "choice",
        value: "dir_file",
        options: [
          { value: "dir_file", label: ["文件&文件夹", "All"] },
          { value: "dir", label: ["只显示文件夹", "Folders"] },
          { value: "file", label: ["只显示文件", "Files"] }
        ]
      },
      { id: "ShowExtension", label: ["显示扩展名", "File extensions"], kind: "toggle", value: true },
      { id: "FileSearchParttern", label: ["筛选文件", "File filter"], kind: "text", value: "*" },
      { id: "ShowHiddenFiles", label: ["显示隐藏文件", "Hidden files"], kind: "toggle", value: false },
      { id: "SplitDirAndFile", label: ["文件夹和文件分开显示", "Group folders & files"], kind: "toggle", value: true }
    ]
  },
  {
    id: "text-actions",
    label: ["文本操作", "Text actions"],
    kind: "text-actions",
    fields: []
  }
];
