import type { ClipHostDismissBehavior } from "./clipHostDismissBehavior";

export type HostHideTrigger =
  | "poll"
  | "pointer"
  | "outsideClick"
  | "foregroundChange"
  | "deactivated"
  | "userDismiss"
  | "shown"
  | "hidden"
  | "keyDown";

export type HostDismissAction = "none" | "collapse" | "hide" | "edgeHide" | "expand";
export type HostFakeFocusAction = "unchanged" | "set" | "clear";
export type HostKeyboardRouting =
  | "notApplicable"
  | "passThrough"
  | "swallowDigit"
  | "swallowNavigation"
  | "swallowEscapeHide";

export type HostHideSnapshot = {
  behavior: ClipHostDismissBehavior;
  visible: boolean;
  isPinned: boolean;
  pointerInHost: boolean;
  hasFakeFocus: boolean;
  noFocusSessionActive: boolean;
  enableNoFocusMode: boolean;
  spaModalOpen: boolean;
  isCollapsed: boolean;
  isLayoutBusy: boolean;
  ignorePointerUntilLeave: boolean;
  moveInteractionActive: boolean;
  isActive: boolean;
  foregroundIsHostRelated: boolean;
  canApplyEdgeTuck: boolean;
  stillVisibleAfterEdgeHide: boolean;
  expandGraceUntil: number;
  noFocusShowGraceUntil: number;
  hasOpenHostOverlay: boolean;
  webViewReady: boolean;
  deferHostKeyboardRouting: boolean;
  foregroundIsOwnedDialog: boolean;
  modifierBlocking: boolean;
  isDigitKey: boolean;
  isEscape: boolean;
  isNavigationKey: boolean;
};

export type HostHideDecision = {
  windowAction: HostDismissAction;
  fakeFocusAction: HostFakeFocusAction;
  keyboardRouting: HostKeyboardRouting;
  listenForOutsideClick: boolean;
  nextIgnorePointerUntilLeave: boolean;
  path: string[];
  reason: string;
};

export const DEFAULT_HOST_HIDE_SNAPSHOT: HostHideSnapshot = {
  behavior: "hide",
  visible: true,
  isPinned: false,
  pointerInHost: false,
  hasFakeFocus: false,
  noFocusSessionActive: true,
  enableNoFocusMode: true,
  spaModalOpen: false,
  isCollapsed: false,
  isLayoutBusy: false,
  ignorePointerUntilLeave: false,
  moveInteractionActive: false,
  isActive: false,
  foregroundIsHostRelated: false,
  canApplyEdgeTuck: true,
  stillVisibleAfterEdgeHide: false,
  expandGraceUntil: 0,
  noFocusShowGraceUntil: 0,
  hasOpenHostOverlay: false,
  webViewReady: true,
  deferHostKeyboardRouting: false,
  foregroundIsOwnedDialog: false,
  modifierBlocking: false,
  isDigitKey: false,
  isEscape: false,
  isNavigationKey: false
};

export type HostHideFacts = {
  trigger: HostHideTrigger;
  snapshot: HostHideSnapshot;
  utcNow: number;
  inExpandGrace: boolean;
  inShowGrace: boolean;
  listen: boolean;
  keyboardEngaged: boolean;
  hideShouldStay: boolean;
  foldBlocksCollapse: boolean;
  edgeShouldStay: boolean;
  shouldClearFakeFocusOnDeactivate: boolean;
  edgeForegroundShouldDismiss: boolean;
};

type ListenOverride = "inherit" | "forceFalse";
type IgnoreOverride = "inherit" | "forceFalse" | "forceTrue";

export type HostHideRuleMeta = {
  id: string;
  triggers: readonly HostHideTrigger[];
  parentId: string;
  label: string;
  reason: string;
  windowAction: HostDismissAction;
  fakeFocusAction: HostFakeFocusAction;
  keyboardRouting: HostKeyboardRouting;
};

type HostHideRule = HostHideRuleMeta & {
  when: (facts: HostHideFacts) => boolean;
  listen: ListenOverride;
  ignore: IgnoreOverride;
};

type RuleDraft = {
  triggers: HostHideTrigger[];
  id: string;
  parentId: string;
  label: string;
  when: (facts: HostHideFacts) => boolean;
  windowAction: HostDismissAction;
  fakeFocusAction: HostFakeFocusAction;
  keyboardRouting: HostKeyboardRouting;
  listen: ListenOverride;
  ignore: IgnoreOverride;
};

function ruleOn(trigger: HostHideTrigger | HostHideTrigger[], id: string): RuleBuilder {
  return new RuleBuilder(Array.isArray(trigger) ? trigger : [trigger], id);
}

class RuleBuilder {
  private readonly draft: RuleDraft;

  constructor(triggers: HostHideTrigger[], id: string) {
    this.draft = {
      triggers,
      id,
      parentId: "start",
      label: id,
      when: () => true,
      windowAction: "none",
      fakeFocusAction: "unchanged",
      keyboardRouting: "notApplicable",
      listen: "inherit",
      ignore: "inherit"
    };
  }

  parent(parentId: string): this {
    this.draft.parentId = parentId;
    return this;
  }

  label(label: string): this {
    this.draft.label = label;
    return this;
  }

  when(fn: (facts: HostHideFacts) => boolean): this {
    this.draft.when = fn;
    return this;
  }

  window(action: HostDismissAction): this {
    this.draft.windowAction = action;
    return this;
  }

  fake(action: HostFakeFocusAction): this {
    this.draft.fakeFocusAction = action;
    return this;
  }

  key(routing: HostKeyboardRouting): this {
    this.draft.keyboardRouting = routing;
    return this;
  }

  stopListen(): this {
    this.draft.listen = "forceFalse";
    return this;
  }

  clearIgnore(): this {
    this.draft.ignore = "forceFalse";
    return this;
  }

  because(reason: string): HostHideRule {
    return {
      id: this.draft.id,
      triggers: this.draft.triggers,
      parentId: this.draft.parentId,
      label: this.draft.label,
      reason,
      windowAction: this.draft.windowAction,
      fakeFocusAction: this.draft.fakeFocusAction,
      keyboardRouting: this.draft.keyboardRouting,
      when: this.draft.when,
      listen: this.draft.listen,
      ignore: this.draft.ignore
    };
  }
}

function shouldListen(s: HostHideSnapshot): boolean {
  return s.visible && !s.isPinned && s.noFocusSessionActive;
}

function computeClearOnDeactivate(s: HostHideSnapshot, inShowGrace: boolean): boolean {
  if (!s.enableNoFocusMode || s.hasOpenHostOverlay || inShowGrace) {
    return false;
  }
  if (s.noFocusSessionActive) {
    return true;
  }
  return !s.isActive;
}

export function buildHostHideFacts(
  trigger: HostHideTrigger,
  s: HostHideSnapshot,
  utcNow: number
): HostHideFacts {
  const inExpandGrace = utcNow < s.expandGraceUntil;
  const inShowGrace = utcNow < s.noFocusShowGraceUntil;
  const hideShouldStay =
    s.isPinned ||
    s.pointerInHost ||
    s.hasFakeFocus ||
    s.spaModalOpen ||
    s.isLayoutBusy ||
    inExpandGrace;
  const foldBlocksCollapse = s.isLayoutBusy || s.isPinned || s.isCollapsed || inExpandGrace;
  const edgeShouldStay =
    s.moveInteractionActive ||
    s.hasFakeFocus ||
    s.pointerInHost ||
    s.isLayoutBusy ||
    inExpandGrace ||
    !(s.noFocusSessionActive || !s.isActive);

  return {
    trigger,
    snapshot: s,
    utcNow,
    inExpandGrace,
    inShowGrace,
    listen: shouldListen(s),
    keyboardEngaged: isKeyboardEngaged(s),
    hideShouldStay,
    foldBlocksCollapse,
    edgeShouldStay,
    shouldClearFakeFocusOnDeactivate: computeClearOnDeactivate(s, inShowGrace),
    edgeForegroundShouldDismiss:
      s.visible && !s.isPinned && !s.spaModalOpen && !s.moveInteractionActive && !s.foregroundIsHostRelated
  };
}

const AUTO_TRIGGERS: HostHideTrigger[] = ["poll", "pointer", "outsideClick", "foregroundChange"];

export const LIFECYCLE_RULES: readonly HostHideRule[] = [
  ruleOn("userDismiss", "user-dismiss")
    .parent("trigger-user")
    .label("置顶 / 弹层也挡不住")
    .window("hide")
    .fake("clear")
    .because("标题栏关闭 / 显式隐藏：置顶也整窗隐藏。"),
  ruleOn("hidden", "hidden")
    .parent("trigger-hidden")
    .label("停窗外钩")
    .fake("clear")
    .stopListen()
    .clearIgnore()
    .because("窗口已隐藏：清假焦点并停钩。"),
  ruleOn("shown", "shown-nofocus")
    .parent("trigger-shown")
    .label("无焦点模式")
    .when((f) => f.snapshot.enableNoFocusMode)
    .fake("set")
    .because("显示且无焦点：置假焦点，键盘钩接管数字键。"),
  ruleOn("shown", "shown-activate")
    .parent("trigger-shown")
    .label("普通激活")
    .fake("clear")
    .stopListen()
    .because("显示且普通激活：不置假焦点，窗口走系统焦点。"),
  ruleOn("deactivated", "deactivated-clear")
    .parent("trigger-deactivated")
    .label("无宽限 / 无浮层")
    .when((f) => f.shouldClearFakeFocusOnDeactivate)
    .fake("clear")
    .because("失活：清假焦点，避免继续吞掉其它窗口的键。"),
  ruleOn("deactivated", "deactivated-keep")
    .parent("trigger-deactivated")
    .label("宽限或浮层")
    .because("失活：宽限 / 浮层 / 未开无焦点 → 保持假焦点。")
];

export const KEYBOARD_RULES: readonly HostHideRule[] = [
  ruleOn("keyDown", "key-pass-session")
    .parent("trigger-key")
    .label("会话未开或不可见")
    .when((f) => !f.snapshot.noFocusSessionActive || !f.snapshot.visible)
    .key("passThrough")
    .because("无焦点会话未开或窗口不可见：键交给前台。"),
  ruleOn("keyDown", "key-pass-dialog")
    .parent("trigger-key")
    .label("自有对话框")
    .when((f) => f.snapshot.foregroundIsOwnedDialog)
    .key("passThrough")
    .because("宿主自有对话框：不吞键。"),
  ruleOn("keyDown", "key-pass-defer")
    .parent("trigger-key")
    .label("可编辑框已接管")
    .when((f) => f.snapshot.deferHostKeyboardRouting)
    .key("passThrough")
    .because("宿主可编辑框已接管：低级钩放行。"),
  ruleOn("keyDown", "key-pass-mod")
    .parent("trigger-key")
    .label("Ctrl / Alt / Win")
    .when((f) => f.snapshot.modifierBlocking)
    .key("passThrough")
    .because("Ctrl / Alt / Win 按下：放行给系统或其它程序。"),
  ruleOn("keyDown", "key-pass-ready")
    .parent("trigger-key")
    .label("WebView 未就绪")
    .when((f) => !f.snapshot.webViewReady)
    .key("passThrough")
    .because("WebView 未就绪：不吞键。"),
  ruleOn("keyDown", "key-not-engaged")
    .parent("trigger-key")
    .label("无假焦点且指针在外")
    .when((f) => !f.keyboardEngaged)
    .key("passThrough")
    .because("无假焦点且指针不在宿主：不截获数字键 / 导航键。"),
  ruleOn("keyDown", "key-digit")
    .parent("key-engaged")
    .label("数字键")
    .when((f) => f.snapshot.isDigitKey)
    .key("swallowDigit")
    .because("已参与：吞数字键并路由到列表粘贴。"),
  ruleOn("keyDown", "key-esc")
    .parent("key-engaged")
    .label("Esc")
    .when((f) => f.snapshot.isEscape)
    .window("hide")
    .fake("clear")
    .key("swallowEscapeHide")
    .because("已参与：Esc 整窗隐藏。"),
  ruleOn("keyDown", "key-nav")
    .parent("key-engaged")
    .label("方向 / Enter / Tab")
    .when((f) => f.snapshot.isNavigationKey)
    .key("swallowNavigation")
    .because("已参与：吞方向键 / Enter / Tab 等到前端。"),
  ruleOn("keyDown", "key-pass")
    .parent("key-engaged")
    .label("其它键")
    .key("passThrough")
    .because("已参与但不是导航 / 数字 / Esc：放行。")
];

export const SHARED_AUTO_GATE_RULES: readonly HostHideRule[] = [
  ruleOn(AUTO_TRIGGERS, "not-visible")
    .parent("auto-gates")
    .label("窗口不可见")
    .when((f) => !f.snapshot.visible)
    .stopListen()
    .because("不可见：不自动消失。"),
  ruleOn(AUTO_TRIGGERS, "move-active")
    .parent("auto-gates")
    .label("拖动 / 改尺寸")
    .when((f) => f.snapshot.moveInteractionActive)
    .because("标题栏拖动 / 系统改尺寸：不自动消失。"),
  ruleOn(AUTO_TRIGGERS, "spa-modal")
    .parent("auto-gates")
    .label("SPA 弹层开着")
    .when((f) => f.snapshot.spaModalOpen)
    .because("SPA 弹层打开：不自动消失。")
];

export const OUTSIDE_CLICK_GATE_RULES: readonly HostHideRule[] = [
  ruleOn("outsideClick", "pointer-inside")
    .parent("outside-click")
    .label("其实点在宿主上")
    .when((f) => f.snapshot.pointerInHost)
    .fake("set")
    .because("点在宿主树上：置假焦点，不消失。"),
  ruleOn("outsideClick", "pinned")
    .parent("outside-click")
    .label("置顶")
    .when((f) => f.snapshot.isPinned)
    .stopListen()
    .because("置顶：点窗外不消失，假焦点保持。")
];

export const FOREGROUND_GATE_RULES: readonly HostHideRule[] = [
  ruleOn("foregroundChange", "foreground-not-edge")
    .parent("foreground")
    .label("不是贴边模式")
    .when((f) => f.snapshot.behavior !== "edgeHide")
    .because("前台变化只驱动贴边隐藏。"),
  ruleOn("foregroundChange", "foreground-pointer-inside")
    .parent("foreground")
    .label("其实点在宿主上")
    .when((f) => f.snapshot.pointerInHost)
    .fake("set")
    .because("点在宿主上引起的前台变化（含 WebView 抢前台）：置假焦点，不贴边。")
];

export const ALL_REGISTERED_RULES: readonly HostHideRule[] = [
  ...LIFECYCLE_RULES,
  ...KEYBOARD_RULES,
  ...SHARED_AUTO_GATE_RULES,
  ...OUTSIDE_CLICK_GATE_RULES,
  ...FOREGROUND_GATE_RULES
];

export function registeredRuleMeta(): HostHideRuleMeta[] {
  return ALL_REGISTERED_RULES.map((r) => ({
    id: r.id,
    triggers: r.triggers,
    parentId: r.parentId,
    label: r.label,
    reason: r.reason,
    windowAction: r.windowAction,
    fakeFocusAction: r.fakeFocusAction,
    keyboardRouting: r.keyboardRouting
  }));
}

function resultNode(
  window: HostDismissAction,
  fake: HostFakeFocusAction,
  keyboard: HostKeyboardRouting
): string {
  if (
    keyboard === "swallowDigit" ||
    keyboard === "swallowNavigation" ||
    keyboard === "swallowEscapeHide" ||
    keyboard === "passThrough"
  ) {
    return "result-key";
  }
  if (window === "hide") {
    return "result-hide";
  }
  if (window === "collapse") {
    return "result-collapse";
  }
  if (window === "expand") {
    return "result-expand";
  }
  if (window === "edgeHide") {
    return "result-edge";
  }
  if (fake === "set") {
    return "result-ff-set";
  }
  if (fake === "clear") {
    return "result-ff-clear";
  }
  return "result-none";
}

function applyRule(rule: HostHideRule, facts: HostHideFacts, path: string[]): HostHideDecision {
  path.push(rule.id);
  const listen = rule.listen === "forceFalse" ? false : facts.listen;
  const ignore =
    rule.ignore === "forceFalse"
      ? false
      : rule.ignore === "forceTrue"
        ? true
        : facts.snapshot.ignorePointerUntilLeave;
  path.push(resultNode(rule.windowAction, rule.fakeFocusAction, rule.keyboardRouting));
  return {
    windowAction: rule.windowAction,
    fakeFocusAction: rule.fakeFocusAction,
    keyboardRouting: rule.keyboardRouting,
    listenForOutsideClick: listen,
    nextIgnorePointerUntilLeave: ignore,
    path,
    reason: rule.reason
  };
}

function tryMatch(rules: readonly HostHideRule[], facts: HostHideFacts, path: string[]): HostHideDecision | null {
  for (const rule of rules) {
    if (rule.triggers.includes(facts.trigger) && rule.when(facts)) {
      return applyRule(rule, facts, path);
    }
  }
  return null;
}

function modeNode(behavior: ClipHostDismissBehavior): string {
  if (behavior === "fold") {
    return "mode-fold";
  }
  if (behavior === "hide") {
    return "mode-hide";
  }
  return "mode-edge";
}

function modeDone(
  window: HostDismissAction,
  fake: HostFakeFocusAction,
  listen: boolean,
  nextIgnore: boolean,
  path: string[],
  leafId: string,
  reason: string
): HostHideDecision {
  path.push(leafId);
  path.push(resultNode(window, fake, "notApplicable"));
  return {
    windowAction: window,
    fakeFocusAction: fake,
    keyboardRouting: "notApplicable",
    listenForOutsideClick: listen,
    nextIgnorePointerUntilLeave: nextIgnore,
    path,
    reason
  };
}

function hideMaintain(facts: HostHideFacts, path: string[]): HostHideDecision {
  path.push(modeNode("hide"));
  if (facts.snapshot.isPinned) {
    return modeDone("none", "unchanged", false, facts.snapshot.ignorePointerUntilLeave, path, "pinned", "置顶：Hide / EdgeHide 不自动隐藏。");
  }
  if (facts.hideShouldStay) {
    return modeDone(
      "none",
      "unchanged",
      facts.listen,
      facts.snapshot.ignorePointerUntilLeave,
      path,
      "hide-engaged",
      "Hide 仍参与：指针 / 假焦点 / 置顶 / 弹层 / 宽限 任一成立则不藏。"
    );
  }
  return modeDone(
    "hide",
    "clear",
    facts.listen,
    facts.snapshot.ignorePointerUntilLeave,
    path,
    "hide-hide",
    "Hide 已脱离：整窗隐藏并清假焦点。"
  );
}

function hideDismiss(facts: HostHideFacts, path: string[], clearFake: boolean): HostHideDecision {
  path.push(modeNode("hide"));
  return modeDone(
    "hide",
    clearFake ? "clear" : "unchanged",
    facts.listen,
    facts.snapshot.ignorePointerUntilLeave,
    path,
    "hide-hide",
    "点窗外：普通隐藏整窗。"
  );
}

function foldMaintain(facts: HostHideFacts, path: string[]): HostHideDecision {
  path.push(modeNode("fold"));
  const s = facts.snapshot;
  if (!s.pointerInHost) {
    if (facts.foldBlocksCollapse) {
      return modeDone(
        "none",
        "unchanged",
        facts.listen,
        false,
        path,
        "fold-pointer-out-block",
        "指针在外，但置顶 / 已折叠 / 布局忙 / 展开宽限挡住收起。假焦点不挡 Fold。"
      );
    }
    return modeDone(
      "collapse",
      "unchanged",
      facts.listen,
      true,
      path,
      "fold-collapse",
      "指针离开展开窗：收到标题栏，并忽略下一次贴边展开直到指针真正离开。"
    );
  }
  if (s.ignorePointerUntilLeave) {
    return modeDone(
      "none",
      "unchanged",
      facts.listen,
      true,
      path,
      "fold-ignore",
      "折叠后指针仍落在标题栏热区：先忽略展开，等指针离开一次。"
    );
  }
  if (s.isCollapsed) {
    return modeDone("expand", "unchanged", facts.listen, false, path, "fold-expand", "已折叠且指针在标题栏热区：展开。");
  }
  return modeDone("none", "unchanged", facts.listen, false, path, "fold-none", "已展开且指针仍在窗内：保持。");
}

function foldDismiss(facts: HostHideFacts, path: string[], clearFake: boolean): HostHideDecision {
  path.push(modeNode("fold"));
  const fake: HostFakeFocusAction = clearFake ? "clear" : "unchanged";
  if (facts.snapshot.isCollapsed) {
    return modeDone(
      "none",
      fake,
      facts.listen,
      facts.snapshot.ignorePointerUntilLeave,
      path,
      "fold-outside-none",
      "点窗外但已经是标题栏：不再收。"
    );
  }
  return modeDone(
    "collapse",
    fake,
    facts.listen,
    true,
    path,
    "fold-collapse",
    "点窗外：强制收到标题栏（绕过展开宽限），并忽略贴边回弹。"
  );
}

function edgeMaintain(facts: HostHideFacts, path: string[]): HostHideDecision {
  path.push(modeNode("edgeHide"));
  if (facts.snapshot.isPinned) {
    return modeDone("none", "unchanged", false, facts.snapshot.ignorePointerUntilLeave, path, "pinned", "置顶：Hide / EdgeHide 不自动隐藏。");
  }
  if (facts.edgeShouldStay) {
    return modeDone(
      "none",
      "unchanged",
      facts.listen,
      facts.snapshot.ignorePointerUntilLeave,
      path,
      "edge-keep",
      "贴边：假焦点 / 指针 / 布局忙 / 宽限 / 仍激活 → 保持展开。"
    );
  }
  if (!facts.snapshot.canApplyEdgeTuck) {
    return modeDone(
      "none",
      "unchanged",
      facts.listen,
      facts.snapshot.ignorePointerUntilLeave,
      path,
      "edge-no-tuck",
      "贴边轮询：窗口不在可贴边位置，不整窗藏（避免拖进屏内像消失）。"
    );
  }
  return modeDone(
    "edgeHide",
    "unchanged",
    facts.listen,
    facts.snapshot.ignorePointerUntilLeave,
    path,
    "edge-tuck",
    "贴边：无假焦点且指针离开，收向屏幕边。"
  );
}

function edgeDismiss(facts: HostHideFacts, path: string[], clearFake: boolean): HostHideDecision {
  path.push(modeNode("edgeHide"));
  const fake: HostFakeFocusAction = clearFake ? "clear" : "unchanged";
  if (!facts.snapshot.canApplyEdgeTuck || facts.snapshot.stillVisibleAfterEdgeHide) {
    return modeDone(
      "hide",
      fake,
      facts.listen,
      facts.snapshot.ignorePointerUntilLeave,
      path,
      "edge-hide-fallback",
      "点窗外贴边失败或仍完全可见：回退普通隐藏。"
    );
  }
  return modeDone(
    "edgeHide",
    fake,
    facts.listen,
    facts.snapshot.ignorePointerUntilLeave,
    path,
    "edge-tuck",
    "点窗外：先贴边收起。"
  );
}

function edgeForeground(facts: HostHideFacts, path: string[]): HostHideDecision {
  if (!facts.edgeForegroundShouldDismiss) {
    return modeDone(
      "none",
      "unchanged",
      facts.listen,
      facts.snapshot.ignorePointerUntilLeave,
      path,
      "foreground-keep",
      "前台仍属宿主相关窗口，或置顶 / 弹层 / 拖动挡住贴边。"
    );
  }
  return edgeDismiss(facts, path, true);
}

function maintain(facts: HostHideFacts, path: string[]): HostHideDecision {
  switch (facts.snapshot.behavior) {
    case "fold":
      return foldMaintain(facts, path);
    case "edgeHide":
      return edgeMaintain(facts, path);
    default:
      return hideMaintain(facts, path);
  }
}

function dismiss(facts: HostHideFacts, path: string[]): HostHideDecision {
  switch (facts.snapshot.behavior) {
    case "fold":
      return foldDismiss(facts, path, true);
    case "edgeHide":
      return edgeDismiss(facts, path, true);
    default:
      return hideDismiss(facts, path, true);
  }
}

function triggerNode(trigger: HostHideTrigger): string {
  switch (trigger) {
    case "poll":
      return "trigger-poll";
    case "pointer":
      return "trigger-pointer";
    case "outsideClick":
      return "trigger-outside";
    case "foregroundChange":
      return "trigger-foreground";
    case "deactivated":
      return "trigger-deactivated";
    case "userDismiss":
      return "trigger-user";
    case "shown":
      return "trigger-shown";
    case "hidden":
      return "trigger-hidden";
    case "keyDown":
      return "trigger-key";
    default:
      return "trigger-poll";
  }
}

/** Same decision tree as BetterClip.Domain.HostHidePolicy.Evaluate. */
export function evaluateHostHidePolicy(
  trigger: HostHideTrigger,
  snapshot: HostHideSnapshot,
  utcNow: number
): HostHideDecision {
  const facts = buildHostHideFacts(trigger, snapshot, utcNow);
  const path = ["start", triggerNode(trigger)];

  const life = tryMatch(LIFECYCLE_RULES, facts, path);
  if (life) {
    return life;
  }

  if (trigger === "keyDown") {
    if (
      facts.keyboardEngaged &&
      facts.snapshot.noFocusSessionActive &&
      facts.snapshot.visible &&
      !facts.snapshot.foregroundIsOwnedDialog &&
      !facts.snapshot.deferHostKeyboardRouting &&
      !facts.snapshot.modifierBlocking &&
      facts.snapshot.webViewReady
    ) {
      path.push("key-engaged");
    }
    const key = tryMatch(KEYBOARD_RULES, facts, path);
    if (key) {
      return key;
    }
  }

  const shared = tryMatch(SHARED_AUTO_GATE_RULES, facts, path);
  if (shared) {
    return shared;
  }

  if (trigger === "foregroundChange") {
    path.push("foreground");
    const fg = tryMatch(FOREGROUND_GATE_RULES, facts, path);
    if (fg) {
      return fg;
    }
    return edgeForeground(facts, path);
  }

  if (trigger === "outsideClick") {
    path.push("outside-click");
    const out = tryMatch(OUTSIDE_CLICK_GATE_RULES, facts, path);
    if (out) {
      return out;
    }
    return dismiss(facts, path);
  }

  return maintain(facts, path);
}

export function isHideEngaged(s: HostHideSnapshot, utcNow: number): boolean {
  return buildHostHideFacts("poll", s, utcNow).hideShouldStay;
}

/** Fake focus or pointer hover keeps keyboard routing engaged, including pinned hosts. */
export function isKeyboardEngaged(s: HostHideSnapshot): boolean {
  return s.hasFakeFocus || s.pointerInHost;
}

export function mergeHostHideSnapshot(patch: Partial<HostHideSnapshot>): HostHideSnapshot {
  return { ...DEFAULT_HOST_HIDE_SNAPSHOT, ...patch };
}
