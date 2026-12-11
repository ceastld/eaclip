/** Mirrors IntelliTools.Contracts.Menu menu session DTOs (camelCase JSON). */

export type MenuItemKind = "Separator" | "Command" | "Folder" | "Check" | "Value";
export type MenuInvokeMode = "None" | "Invoke" | "InvokeAndExpand";
export type MenuRefreshScope = "None" | "Node" | "ParentChildren" | "Root" | "Session";
export type MenuLoadStatus = "Ready" | "Empty" | "Error";

export type SuperMenuCheckState = {
  isChecked: boolean;
};

export type SuperMenuValueState = {
  min: number;
  max: number;
  step?: number;
  current: number;
};

export type SuperMenuVisual = {
  opacity?: number;
  iconSize?: number;
};

export type SuperMenuPayload = {
  path?: string;
  url?: string;
  actionId?: string;
  windowHandle?: number;
};

export type SuperMenuNode = {
  id: string;
  kind: MenuItemKind;
  title: string;
  description?: string;
  icon?: string;
  isEnabled?: boolean;
  invokeMode?: MenuInvokeMode;
  keepOpenOnInvoke?: boolean;
  hasChildren?: boolean;
  hasContextMenu?: boolean;
  check?: SuperMenuCheckState;
  value?: SuperMenuValueState;
  visual?: SuperMenuVisual;
  role?: string;
  payload?: SuperMenuPayload;
};

export type SuperMenuHostStyle = {
  menuFontSize: number;
  iconSize: number;
  menuMaxWidth: number;
  showMenuLocation?: number;
};

export type SuperMenuNodePage = {
  items: SuperMenuNode[];
  status: MenuLoadStatus;
  message?: string;
  hasMore?: boolean;
  nextCursor?: string;
};

export type SuperMenuSessionSnapshot = {
  sessionId: string;
  /** Verb action that created the session (window / file / favor / …). May be numeric from JSON enums. */
  action?: string | number;
  style: SuperMenuHostStyle;
  root: SuperMenuNodePage;
  message?: string;
};

export type SuperMenuInvokeResult = {
  closeMenu: boolean;
  refresh?: MenuRefreshScope;
  patchedItem?: SuperMenuNode | null;
  message?: string;
};

export type SuperMenuOpenColumn = {
  /** Parent node id that opened this column; empty for root. */
  parentId: string;
  /** children | context-menu */
  collection: "children" | "context-menu";
  /** Anchor Y of the hovered/clicked row top within the previous column (CSS px). */
  anchorTop: number;
  /** Row vertical mid within the previous column — used to gently center child columns. */
  anchorMid?: number;
  items: SuperMenuNode[];
  loading?: boolean;
  /** Host child paging — more batches available. */
  hasMore?: boolean;
  nextCursor?: string | null;
  loadingMore?: boolean;
};

export const DEFAULT_SUPER_MENU_STYLE: SuperMenuHostStyle = {
  menuFontSize: 13,
  iconSize: 16,
  menuMaxWidth: 280
};

/** Dev-only: set true to use local mock tree instead of /api/menu. */
export const USE_SUPER_MENU_MOCK = false;
