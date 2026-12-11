import type { SuperMenuNode, SuperMenuSessionSnapshot } from "./superMenuTypes";
import { DEFAULT_SUPER_MENU_STYLE } from "./superMenuTypes";

/** Fake subtree for mock lazy expand. */
const LAZY_BOOKMARKS: SuperMenuNode[] = [
  {
    id: "bm-work",
    kind: "Folder",
    title: "工作",
    hasChildren: true,
    icon: "fa:Light_Briefcase",
    invokeMode: "None"
  },
  {
    id: "bm-read",
    kind: "Command",
    title: "稍后阅读",
    invokeMode: "Invoke",
    icon: "fa:Light_BookOpen"
  },
  { id: "bm-sep", kind: "Separator", title: "" },
  {
    id: "bm-manage",
    kind: "Command",
    title: "管理书签…",
    invokeMode: "Invoke",
    keepOpenOnInvoke: true,
    icon: "fa:Light_Cog"
  }
];

const LAZY_WINDOWS: SuperMenuNode[] = [
  {
    id: "win-explorer",
    kind: "Command",
    title: "文件资源管理器",
    description: "explorer.exe",
    invokeMode: "Invoke",
    icon: "fa:Light_FolderOpen"
  },
  {
    id: "win-code",
    kind: "Command",
    title: "Cursor",
    description: "Cursor.exe",
    invokeMode: "Invoke",
    icon: "fa:Light_Code"
  }
];

const MOCK_ROOT: SuperMenuNode[] = [
  {
    id: "favor-add",
    kind: "Command",
    title: "添加到收藏",
    invokeMode: "Invoke",
    keepOpenOnInvoke: true,
    icon: "fa:Light_Star"
  },
  {
    id: "favor-windows",
    kind: "Folder",
    title: "打开的窗口",
    hasChildren: true,
    invokeMode: "None",
    icon: "fa:Light_WindowMaximize",
    role: "window"
  },
  {
    id: "favor-bookmarks",
    kind: "Folder",
    title: "浏览器书签",
    hasChildren: true,
    invokeMode: "None",
    icon: "fa:Light_Bookmark",
    role: "bookmark"
  },
  { id: "sep-1", kind: "Separator", title: "" },
  {
    id: "favor-dev",
    kind: "Folder",
    title: "开发常用",
    hasChildren: true,
    invokeMode: "None",
    icon: "fa:Light_CodeBranch",
    role: "favor"
  },
  {
    id: "favor-settings",
    kind: "Command",
    title: "超级菜单设置",
    invokeMode: "Invoke",
    hasContextMenu: true,
    icon: "fa:Light_Cog",
    role: "setting"
  }
];

const MOCK_CHILDREN: Record<string, SuperMenuNode[]> = {
  "favor-windows": LAZY_WINDOWS,
  "favor-bookmarks": LAZY_BOOKMARKS,
  "favor-dev": [
    {
      id: "favor-dev-repo",
      kind: "Command",
      title: "quicker-workspace",
      description: "打开仓库根目录",
      invokeMode: "Invoke",
      icon: "fa:Light_Folder"
    },
    {
      id: "favor-dev-deep",
      kind: "Folder",
      title: "再展一层（演示）",
      hasChildren: true,
      invokeMode: "None",
      icon: "fa:Light_ChevronRight"
    }
  ],
  "favor-dev-deep": [
    {
      id: "favor-dev-clip-deep-a",
      kind: "Command",
      title: "子项 A",
      invokeMode: "Invoke"
    },
    {
      id: "favor-dev-clip-deep-b",
      kind: "Check",
      title: "子项 B（可勾选）",
      check: { isChecked: true },
      invokeMode: "Invoke",
      keepOpenOnInvoke: true
    },
    {
      id: "favor-dev-clip-deep-disabled",
      kind: "Command",
      title: "已禁用项",
      isEnabled: false,
      invokeMode: "Invoke"
    }
  ]
};

const MOCK_CONTEXT: Record<string, SuperMenuNode[]> = {
  "favor-settings": [
    {
      id: "ctx-open-settings",
      kind: "Command",
      title: "打开设置页",
      invokeMode: "Invoke",
      icon: "fa:Light_Cog"
    }
  ]
};

export function buildSuperMenuDevPreviewSession(): SuperMenuSessionSnapshot {
  return {
    sessionId: `dev-super-menu-${Date.now()}`,
    style: { ...DEFAULT_SUPER_MENU_STYLE },
    root: {
      items: MOCK_ROOT,
      status: "Ready"
    },
    message: "Dev preview session"
  };
}

export async function loadSuperMenuDevChildren(nodeId: string): Promise<SuperMenuNode[]> {
  await new Promise((r) => setTimeout(r, 180));
  return MOCK_CHILDREN[nodeId] ?? [];
}

export async function loadSuperMenuDevContextMenu(nodeId: string): Promise<SuperMenuNode[]> {
  await new Promise((r) => setTimeout(r, 120));
  return MOCK_CONTEXT[nodeId] ?? [];
}

export function invokeSuperMenuDevNode(node: SuperMenuNode): {
  closeMenu: boolean;
  message: string;
  patchedItem?: SuperMenuNode;
} {
  if (node.kind === "Check") {
    const nextChecked = !node.check?.isChecked;
    return {
      closeMenu: !node.keepOpenOnInvoke,
      message: `${node.title}: ${nextChecked ? "on" : "off"}`,
      patchedItem: { ...node, check: { isChecked: nextChecked } }
    };
  }
  return {
    closeMenu: !node.keepOpenOnInvoke && node.invokeMode !== "None",
    message: `Invoke: ${node.title}`
  };
}
