import type { ClipHostDismissBehavior } from "./clipHostDismissBehavior";
import {
  mergeHostHideSnapshot,
  registeredRuleMeta,
  type HostDismissAction,
  type HostFakeFocusAction,
  type HostHideRuleMeta,
  type HostHideSnapshot,
  type HostHideTrigger,
  type HostKeyboardRouting
} from "./hostHidePolicy";

export type HidePolicyNodeKind = "start" | "group" | "trigger" | "gate" | "mode" | "result";

export type HidePolicyResultTone =
  | "none"
  | "hide"
  | "collapse"
  | "expand"
  | "edge"
  | "ff-set"
  | "ff-clear"
  | "key";

export type HidePolicyTreeNode = {
  key: string;
  id?: string;
  ids?: readonly string[];
  label: string;
  detail?: string;
  kind: HidePolicyNodeKind;
  tone?: HidePolicyResultTone;
  children?: HidePolicyTreeNode[];
};

export type HidePolicyScenario = {
  id: string;
  group: string;
  title: string;
  trigger: HostHideTrigger;
  snapshot: HostHideSnapshot;
};

export const HOST_HIDE_TRIGGER_OPTIONS: ReadonlyArray<{ value: HostHideTrigger; label: string }> = [
  { value: "poll", label: "轮询 / 自动" },
  { value: "pointer", label: "指针进出" },
  { value: "outsideClick", label: "点窗外" },
  { value: "foregroundChange", label: "前台窗口变化" },
  { value: "deactivated", label: "窗口失活" },
  { value: "userDismiss", label: "用户关闭" },
  { value: "shown", label: "窗口显示" },
  { value: "hidden", label: "窗口隐藏" },
  { value: "keyDown", label: "按键" }
];

export const HOST_HIDE_BEHAVIOR_OPTIONS: ReadonlyArray<{
  value: ClipHostDismissBehavior;
  label: string;
}> = [
  { value: "hide", label: "普通隐藏" },
  { value: "fold", label: "自动折叠" },
  { value: "edgeHide", label: "贴边隐藏" }
];

export function formatWindowAction(action: HostDismissAction): string {
  switch (action) {
    case "hide":
      return "整窗隐藏";
    case "collapse":
      return "收到标题栏";
    case "expand":
      return "展开";
    case "edgeHide":
      return "贴边收起";
    default:
      return "不动作";
  }
}

export function formatFakeFocus(action: HostFakeFocusAction): string {
  switch (action) {
    case "set":
      return "置假焦点";
    case "clear":
      return "清假焦点";
    default:
      return "假焦点不变";
  }
}

export function formatKeyboard(routing: HostKeyboardRouting): string {
  switch (routing) {
    case "passThrough":
      return "放行";
    case "swallowDigit":
      return "吞数字键";
    case "swallowNavigation":
      return "吞导航键";
    case "swallowEscapeHide":
      return "Esc 隐藏";
    default:
      return "不适用";
  }
}

let nextTreeKey = 0;

function treeKey(): string {
  nextTreeKey += 1;
  return `hp-${nextTreeKey}`;
}

function toneFor(meta: HostHideRuleMeta): HidePolicyResultTone {
  if (
    meta.keyboardRouting === "passThrough" ||
    meta.keyboardRouting === "swallowDigit" ||
    meta.keyboardRouting === "swallowNavigation" ||
    meta.keyboardRouting === "swallowEscapeHide"
  ) {
    return "key";
  }
  if (meta.windowAction === "hide") {
    return "hide";
  }
  if (meta.windowAction === "collapse") {
    return "collapse";
  }
  if (meta.windowAction === "expand") {
    return "expand";
  }
  if (meta.windowAction === "edgeHide") {
    return "edge";
  }
  if (meta.fakeFocusAction === "set") {
    return "ff-set";
  }
  if (meta.fakeFocusAction === "clear") {
    return "ff-clear";
  }
  return "none";
}

function resultLabel(meta: HostHideRuleMeta): string {
  if (meta.keyboardRouting === "swallowDigit") {
    return "吞数字键 · 列表粘贴";
  }
  if (meta.keyboardRouting === "swallowEscapeHide") {
    return "整窗隐藏 · 清假焦点";
  }
  if (meta.keyboardRouting === "swallowNavigation") {
    return "吞导航键";
  }
  if (meta.keyboardRouting === "passThrough") {
    return "放行";
  }
  if (meta.windowAction === "hide" && meta.fakeFocusAction === "clear") {
    return "整窗隐藏 · 清假焦点";
  }
  if (meta.windowAction === "hide") {
    return "整窗隐藏";
  }
  if (meta.windowAction === "collapse") {
    return "收到标题栏";
  }
  if (meta.windowAction === "expand") {
    return "展开";
  }
  if (meta.windowAction === "edgeHide") {
    return "贴边收起";
  }
  if (meta.fakeFocusAction === "set") {
    return "置假焦点";
  }
  if (meta.fakeFocusAction === "clear") {
    return "清假焦点";
  }
  return "不动作";
}

function node(
  kind: HidePolicyNodeKind,
  label: string,
  opts: {
    id?: string;
    ids?: readonly string[];
    detail?: string;
    tone?: HidePolicyResultTone;
    children?: HidePolicyTreeNode[];
  } = {}
): HidePolicyTreeNode {
  return { key: treeKey(), kind, label, ...opts };
}

function result(tone: HidePolicyResultTone, label: string, id: string): HidePolicyTreeNode {
  return node("result", label, { id, tone });
}

function leafFromMeta(meta: HostHideRuleMeta): HidePolicyTreeNode {
  const tone = toneFor(meta);
  return node("gate", meta.label, {
    id: meta.id,
    children: [result(tone, resultLabel(meta), resultId(tone))]
  });
}

function resultId(tone: HidePolicyResultTone): string {
  switch (tone) {
    case "hide":
      return "result-hide";
    case "collapse":
      return "result-collapse";
    case "expand":
      return "result-expand";
    case "edge":
      return "result-edge";
    case "ff-set":
      return "result-ff-set";
    case "ff-clear":
      return "result-ff-clear";
    case "key":
      return "result-key";
    default:
      return "result-none";
  }
}

function rulesUnder(parentId: string, metas: readonly HostHideRuleMeta[]): HidePolicyTreeNode[] {
  return metas.filter((m) => m.parentId === parentId).map(leafFromMeta);
}

function autoGateLeaves(metas: readonly HostHideRuleMeta[]): HidePolicyTreeNode[] {
  return rulesUnder("auto-gates", metas);
}

function modeMaintainBranch(): HidePolicyTreeNode[] {
  return [
    node("mode", "自动折叠", {
      id: "mode-fold",
      detail: "假焦点不挡收起",
      children: [
        node("gate", "指针在已折叠标题栏", {
          id: "fold-expand",
          children: [result("expand", "展开", "result-expand")]
        }),
        node("gate", "指针离开已展开窗", {
          id: "fold-collapse",
          children: [result("collapse", "收到标题栏 · 忽略回弹", "result-collapse")]
        }),
        node("gate", "刚收起，指针仍在热区", {
          id: "fold-ignore",
          children: [result("none", "不展开", "result-none")]
        }),
        node("gate", "置顶 / 宽限 / 忙 / 已折叠", {
          id: "fold-pointer-out-block",
          children: [result("none", "不收", "result-none")]
        }),
        node("gate", "已展开且指针仍在内", {
          id: "fold-none",
          children: [result("none", "保持", "result-none")]
        })
      ]
    }),
    node("mode", "普通隐藏", {
      id: "mode-hide",
      detail: "假焦点挡住自动藏",
      children: [
        node("gate", "仍参与", {
          id: "hide-engaged",
          children: [result("none", "保持", "result-none")]
        }),
        node("gate", "已脱离", {
          id: "hide-hide",
          children: [result("hide", "整窗隐藏 · 清假焦点", "result-hide")]
        }),
        node("gate", "置顶", {
          id: "pinned",
          children: [result("none", "保持", "result-none")]
        })
      ]
    }),
    node("mode", "贴边隐藏", {
      id: "mode-edge",
      children: [
        node("gate", "假焦点 / 悬停 / 忙 / 宽限 / 仍激活", {
          id: "edge-keep",
          children: [result("none", "保持展开", "result-none")]
        }),
        node("gate", "不在可贴边位置", {
          id: "edge-no-tuck",
          children: [result("none", "不整窗藏", "result-none")]
        }),
        node("gate", "无假焦点且指针离开", {
          id: "edge-tuck",
          children: [result("edge", "贴边收起", "result-edge")]
        })
      ]
    })
  ];
}

function buildPolicyTree(): HidePolicyTreeNode {
  nextTreeKey = 0;
  const metas = registeredRuleMeta();

  return node("start", "起点", {
    id: "start",
    detail: "每次触发走同一棵树（规则代码注册）",
    children: [
      node("trigger", "用户关闭", {
        id: "trigger-user",
        children: rulesUnder("trigger-user", metas)
      }),
      node("trigger", "窗口已隐藏", {
        id: "trigger-hidden",
        children: rulesUnder("trigger-hidden", metas)
      }),
      node("trigger", "窗口显示", {
        id: "trigger-shown",
        children: rulesUnder("trigger-shown", metas)
      }),
      node("trigger", "窗口失活", {
        id: "trigger-deactivated",
        children: rulesUnder("trigger-deactivated", metas)
      }),
      node("trigger", "按键", {
        id: "trigger-key",
        children: [
          ...rulesUnder("trigger-key", metas),
          node("gate", "已参与", {
            id: "key-engaged",
            children: rulesUnder("key-engaged", metas)
          })
        ]
      }),
      node("trigger", "轮询 / 指针", {
        ids: ["trigger-poll", "trigger-pointer"],
        detail: "50ms poll 或指针进出",
        children: [...autoGateLeaves(metas), ...modeMaintainBranch()]
      }),
      node("trigger", "点窗外", {
        id: "trigger-outside",
        children: [
          ...autoGateLeaves(metas),
          node("gate", "点窗外判定", {
            id: "outside-click",
            children: [
              ...rulesUnder("outside-click", metas),
              node("mode", "自动折叠", {
                id: "mode-fold",
                children: [
                  node("gate", "还是展开窗", {
                    id: "fold-collapse",
                    children: [result("collapse", "强制收到标题栏", "result-collapse")]
                  }),
                  node("gate", "已经是标题栏", {
                    id: "fold-outside-none",
                    children: [result("none", "不再收", "result-none")]
                  })
                ]
              }),
              node("mode", "普通隐藏", {
                id: "mode-hide",
                children: [
                  node("gate", "未置顶", {
                    id: "hide-hide",
                    children: [result("hide", "整窗隐藏 · 清假焦点", "result-hide")]
                  })
                ]
              }),
              node("mode", "贴边隐藏", {
                id: "mode-edge",
                children: [
                  node("gate", "可贴边", {
                    id: "edge-tuck",
                    children: [result("edge", "贴边收起", "result-edge")]
                  }),
                  node("gate", "贴不了或仍完全可见", {
                    id: "edge-hide-fallback",
                    children: [result("hide", "回退整窗隐藏", "result-hide")]
                  })
                ]
              })
            ]
          })
        ]
      }),
      node("trigger", "前台窗口变化", {
        id: "trigger-foreground",
        children: [
          ...autoGateLeaves(metas),
          node("gate", "前台判定", {
            id: "foreground",
            children: [
              ...rulesUnder("foreground", metas),
              node("gate", "前台仍属宿主 / 置顶 / 弹层", {
                id: "foreground-keep",
                children: [result("none", "不动作", "result-none")]
              }),
              node("gate", "可贴边", {
                id: "edge-tuck",
                children: [result("edge", "贴边收起", "result-edge")]
              }),
              node("gate", "贴不了或仍完全可见", {
                id: "edge-hide-fallback",
                children: [result("hide", "回退整窗隐藏", "result-hide")]
              })
            ]
          })
        ]
      })
    ]
  });
}

export const HOST_HIDE_POLICY_TREE: HidePolicyTreeNode = buildPolicyTree();

export function nodePathIds(treeNode: HidePolicyTreeNode): readonly string[] {
  return treeNode.ids ?? (treeNode.id ? [treeNode.id] : []);
}

export function nodeMatchesPath(
  treeNode: HidePolicyTreeNode,
  path: readonly string[],
  index: number
): boolean {
  const ids = nodePathIds(treeNode);
  if (ids.length === 0) {
    return treeNode.children?.some((child) => nodeMatchesPath(child, path, index)) ?? false;
  }
  if (index >= path.length || !ids.includes(path[index])) {
    return false;
  }
  return true;
}

export function labelsForDecisionPath(
  path: readonly string[],
  root: HidePolicyTreeNode = HOST_HIDE_POLICY_TREE
): string[] {
  const labels: string[] = [];
  const walk = (treeNode: HidePolicyTreeNode, index: number): boolean => {
    const ids = nodePathIds(treeNode);
    if (ids.length === 0) {
      return treeNode.children?.some((child) => walk(child, index)) ?? false;
    }
    if (!nodeMatchesPath(treeNode, path, index)) {
      return false;
    }
    labels.push(treeNode.label);
    if (index >= path.length - 1) {
      return true;
    }
    return treeNode.children?.some((child) => walk(child, index + 1)) ?? true;
  };
  walk(root, 0);
  return labels;
}

function scenario(
  id: string,
  group: string,
  title: string,
  trigger: HostHideTrigger,
  patch: Partial<HostHideSnapshot>
): HidePolicyScenario {
  return { id, group, title, trigger, snapshot: mergeHostHideSnapshot(patch) };
}

export const HOST_HIDE_SCENARIOS: readonly HidePolicyScenario[] = [
  scenario("user-pinned", "用户关闭", "置顶时点关闭", "userDismiss", { isPinned: true, hasFakeFocus: true }),
  scenario("shown-nofocus", "显示 / 隐藏", "显示且无焦点", "shown", { enableNoFocusMode: true }),
  scenario("shown-activate", "显示 / 隐藏", "显示且普通激活", "shown", {
    enableNoFocusMode: false,
    noFocusSessionActive: false
  }),
  scenario("hidden", "显示 / 隐藏", "窗口隐藏", "hidden", { hasFakeFocus: true }),
  scenario("deact-clear", "假焦点", "失活清假焦点", "deactivated", { hasFakeFocus: true }),
  scenario("deact-grace", "假焦点", "失活但在显示宽限内", "deactivated", {
    hasFakeFocus: true,
    noFocusShowGraceUntil: 800
  }),
  scenario("deact-overlay", "假焦点", "失活但 SPA 浮层开着", "deactivated", {
    hasFakeFocus: true,
    hasOpenHostOverlay: true
  }),
  scenario("hide-poll", "普通隐藏", "轮询已脱离", "poll", { behavior: "hide" }),
  scenario("hide-ff", "普通隐藏", "假焦点挡住自动藏", "poll", { behavior: "hide", hasFakeFocus: true }),
  scenario("hide-pointer", "普通隐藏", "指针在窗内", "poll", { behavior: "hide", pointerInHost: true }),
  scenario("hide-pin", "普通隐藏", "置顶", "poll", { behavior: "hide", isPinned: true }),
  scenario("hide-grace", "普通隐藏", "展开宽限", "poll", { behavior: "hide", expandGraceUntil: 800 }),
  scenario("hide-spa-out", "普通隐藏", "弹层时点窗外", "outsideClick", {
    behavior: "hide",
    spaModalOpen: true
  }),
  scenario("hide-move-out", "普通隐藏", "拖动时点窗外", "outsideClick", {
    behavior: "hide",
    moveInteractionActive: true
  }),
  scenario("hide-out", "普通隐藏", "点窗外", "outsideClick", { behavior: "hide", hasFakeFocus: true }),
  scenario("click-in", "假焦点", "点在宿主上", "outsideClick", { pointerInHost: true }),
  scenario("fold-expand", "自动折叠", "指针在已折叠标题栏", "pointer", {
    behavior: "fold",
    isCollapsed: true,
    pointerInHost: true
  }),
  scenario("fold-leave", "自动折叠", "指针离开已展开窗", "pointer", { behavior: "fold" }),
  scenario("fold-ff", "自动折叠", "假焦点不挡收起", "pointer", { behavior: "fold", hasFakeFocus: true }),
  scenario("fold-ignore", "自动折叠", "刚收起指针仍在热区", "pointer", {
    behavior: "fold",
    isCollapsed: true,
    pointerInHost: true,
    ignorePointerUntilLeave: true
  }),
  scenario("fold-pin-out", "自动折叠", "置顶不收起", "pointer", { behavior: "fold", isPinned: true }),
  scenario("fold-pin-in", "自动折叠", "置顶仍可展开", "pointer", {
    behavior: "fold",
    isPinned: true,
    isCollapsed: true,
    pointerInHost: true
  }),
  scenario("fold-busy", "自动折叠", "布局忙不收起", "pointer", { behavior: "fold", isLayoutBusy: true }),
  scenario("fold-out-click", "自动折叠", "点窗外绕过宽限", "outsideClick", {
    behavior: "fold",
    expandGraceUntil: 800
  }),
  scenario("edge-poll", "贴边隐藏", "轮询应收起", "poll", { behavior: "edgeHide" }),
  scenario("edge-ff", "贴边隐藏", "假焦点保持展开", "poll", { behavior: "edgeHide", hasFakeFocus: true }),
  scenario("edge-hover", "贴边隐藏", "指针悬停保持", "poll", {
    behavior: "edgeHide",
    pointerInHost: true
  }),
  scenario("edge-busy", "贴边隐藏", "布局忙保持", "poll", { behavior: "edgeHide", isLayoutBusy: true }),
  scenario("edge-no-tuck", "贴边隐藏", "不在边缘不整窗藏", "poll", {
    behavior: "edgeHide",
    canApplyEdgeTuck: false
  }),
  scenario("edge-out", "贴边隐藏", "点窗外先贴边", "outsideClick", { behavior: "edgeHide" }),
  scenario("edge-fallback", "贴边隐藏", "贴边失败回退隐藏", "outsideClick", {
    behavior: "edgeHide",
    canApplyEdgeTuck: false
  }),
  scenario("pin-out-click", "键盘接管", "置顶点窗外保持键盘", "outsideClick", {
    behavior: "hide",
    isPinned: true,
    hasFakeFocus: true
  }),
  scenario("fg-pinned-fold", "键盘接管", "固定 Fold 前台变化保持假焦点", "foregroundChange", {
    behavior: "fold",
    isPinned: true,
    hasFakeFocus: true
  }),
  scenario("fg-hide", "贴边隐藏", "前台变化但不是贴边模式", "foregroundChange", { behavior: "hide" }),
  scenario("fg-related", "贴边隐藏", "前台仍是宿主", "foregroundChange", {
    behavior: "edgeHide",
    foregroundIsHostRelated: true
  }),
  scenario("fg-other", "贴边隐藏", "前台换成其它程序", "foregroundChange", { behavior: "edgeHide" }),
  scenario("fg-click-ui", "贴边隐藏", "点在界面上不收起", "foregroundChange", {
    behavior: "edgeHide",
    pointerInHost: true
  }),
  scenario("key-session", "键盘", "会话未开", "keyDown", { noFocusSessionActive: false, isDigitKey: true }),
  scenario("key-dialog", "键盘", "自有对话框", "keyDown", {
    foregroundIsOwnedDialog: true,
    hasFakeFocus: true,
    isDigitKey: true
  }),
  scenario("key-defer", "键盘", "搜索框已接管", "keyDown", {
    deferHostKeyboardRouting: true,
    pointerInHost: true,
    isDigitKey: true
  }),
  scenario("key-mod", "键盘", "按着 Ctrl", "keyDown", {
    modifierBlocking: true,
    hasFakeFocus: true,
    isDigitKey: true
  }),
  scenario("key-pinned-hover", "键盘", "置顶悬停可数字键", "keyDown", {
    isPinned: true,
    pointerInHost: true,
    isDigitKey: true
  }),
  scenario("key-idle", "键盘", "未参与不吞数字键", "keyDown", { isDigitKey: true }),
  scenario("key-fold-digit", "键盘", "Fold 指针在标题栏可数字键", "keyDown", {
    behavior: "fold",
    pointerInHost: true,
    isDigitKey: true
  }),
  scenario("key-collapsed-fold", "键盘", "Fold 已折叠保留假焦点可数字键", "keyDown", {
    behavior: "fold",
    isCollapsed: true,
    hasFakeFocus: true,
    isDigitKey: true
  }),
  scenario("key-esc", "键盘", "假焦点下 Esc", "keyDown", { hasFakeFocus: true, isEscape: true }),
  scenario("key-nav", "键盘", "假焦点下方向键", "keyDown", { hasFakeFocus: true, isNavigationKey: true })
];

export type HostHitTestCase = {
  id: string;
  title: string;
  inside: boolean;
  detail: string;
};

export const HOST_HIT_TEST_CASES: readonly HostHitTestCase[] = [
  {
    id: "foreign-above",
    title: "重叠的其它顶层窗在上面",
    inside: false,
    detail: "Quicker 设置等盖住剪贴板时，点在对方窗上算出窗。"
  },
  {
    id: "webview-chrome",
    title: "WebView2 / 自有客户区",
    inside: true,
    detail: "搜索、标签、HTML 标题栏点在宿主树上。"
  },
  {
    id: "foreign-behind",
    title: "后面的窗透过分层标题栏",
    inside: true,
    detail: "WindowFromPoint 落到后面的窗，但点仍在宿主矩形内 → 算窗内。"
  },
  {
    id: "same-process",
    title: "同进程伴侣窗",
    inside: true,
    detail: "超级面板 / 主窗口点不算点窗外。"
  },
  {
    id: "quicker-panel",
    title: "Quicker 面板 chrome",
    inside: true,
    detail: "IgnoreWindow / NoActivate 面板不算点窗外；设置窗仍是外来。"
  }
];
