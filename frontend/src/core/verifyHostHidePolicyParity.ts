/**
 * Parity check: C# HostHidePolicyArchitectureTests exports hostHidePolicy.golden.json;
 * this script re-evaluates the same leaf ids via the TS policy and compares window/fake/key/path.
 *
 * Usage (from IntelliTools.Frontend):
 *   npm run verify:hide-policy
 */
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  evaluateHostHidePolicy,
  mergeHostHideSnapshot,
  registeredRuleMeta,
  type HostHideSnapshot,
  type HostHideTrigger
} from "./hostHidePolicy.ts";

type GoldenCase = {
  id: string;
  trigger: string;
  window: string;
  fake: string;
  key: string;
  path: string[];
};

type Golden = {
  rules: Array<{ Id: string; ParentId: string; Label: string }>;
  cases: GoldenCase[];
};

const triggerMap: Record<string, HostHideTrigger> = {
  Poll: "poll",
  Pointer: "pointer",
  OutsideClick: "outsideClick",
  ForegroundChange: "foregroundChange",
  Deactivated: "deactivated",
  UserDismiss: "userDismiss",
  Shown: "shown",
  Hidden: "hidden",
  KeyDown: "keyDown"
};

const windowMap: Record<string, string> = {
  none: "None",
  collapse: "Collapse",
  hide: "Hide",
  edgeHide: "EdgeHide",
  expand: "Expand"
};

const fakeMap: Record<string, string> = {
  unchanged: "Unchanged",
  set: "Set",
  clear: "Clear"
};

const keyMap: Record<string, string> = {
  notApplicable: "NotApplicable",
  passThrough: "PassThrough",
  swallowDigit: "SwallowDigit",
  swallowNavigation: "SwallowNavigation",
  swallowEscapeHide: "SwallowEscapeHide"
};

/** Snapshots aligned with C# RuleHits + mode extras (same order/ids). */
function snapshotFor(id: string): HostHideSnapshot {
  const base = mergeHostHideSnapshot({});
  switch (id) {
    case "user-dismiss":
      return mergeHostHideSnapshot({ isPinned: true });
    case "hidden":
      return mergeHostHideSnapshot({ hasFakeFocus: true });
    case "shown-nofocus":
      return mergeHostHideSnapshot({ enableNoFocusMode: true });
    case "shown-activate":
      return mergeHostHideSnapshot({ enableNoFocusMode: false, noFocusSessionActive: false });
    case "deactivated-clear":
      return mergeHostHideSnapshot({ hasFakeFocus: true });
    case "deactivated-keep":
      return mergeHostHideSnapshot({ hasFakeFocus: true, noFocusShowGraceUntil: 800 });
    case "key-pass-session":
      return mergeHostHideSnapshot({ noFocusSessionActive: false, isDigitKey: true });
    case "key-pass-dialog":
      return mergeHostHideSnapshot({
        foregroundIsOwnedDialog: true,
        isDigitKey: true,
        hasFakeFocus: true
      });
    case "key-pass-defer":
      return mergeHostHideSnapshot({
        deferHostKeyboardRouting: true,
        pointerInHost: true,
        isDigitKey: true
      });
    case "key-pass-mod":
      return mergeHostHideSnapshot({ modifierBlocking: true, hasFakeFocus: true, isDigitKey: true });
    case "key-pass-ready":
      return mergeHostHideSnapshot({ webViewReady: false, hasFakeFocus: true, isDigitKey: true });
    case "key-not-engaged":
      return mergeHostHideSnapshot({ isDigitKey: true });
    case "key-digit":
      return mergeHostHideSnapshot({ hasFakeFocus: true, isDigitKey: true });
    case "key-esc":
      return mergeHostHideSnapshot({ hasFakeFocus: true, isEscape: true });
    case "key-nav":
      return mergeHostHideSnapshot({ hasFakeFocus: true, isNavigationKey: true });
    case "key-pass":
      return mergeHostHideSnapshot({ hasFakeFocus: true });
    case "not-visible":
      return mergeHostHideSnapshot({ visible: false });
    case "move-active":
      return mergeHostHideSnapshot({ moveInteractionActive: true });
    case "spa-modal":
      return mergeHostHideSnapshot({ spaModalOpen: true });
    case "pointer-inside":
      return mergeHostHideSnapshot({ pointerInHost: true });
    case "pinned":
      return mergeHostHideSnapshot({ isPinned: true });
    case "foreground-not-edge":
      return mergeHostHideSnapshot({ behavior: "hide" });
    case "foreground-pointer-inside":
      return mergeHostHideSnapshot({ behavior: "edgeHide", pointerInHost: true });
    case "mode-hide-hide":
      return mergeHostHideSnapshot({ behavior: "hide" });
    case "mode-fold-collapse":
      return mergeHostHideSnapshot({ behavior: "fold" });
    case "mode-fold-expand":
      return mergeHostHideSnapshot({ behavior: "fold", isCollapsed: true, pointerInHost: true });
    case "mode-edge-tuck":
      return mergeHostHideSnapshot({ behavior: "edgeHide" });
    case "mode-edge-busy":
      return mergeHostHideSnapshot({ behavior: "edgeHide", isLayoutBusy: true });
    case "key-pinned-hover":
      return mergeHostHideSnapshot({ isPinned: true, pointerInHost: true, isDigitKey: true });
    case "key-collapsed-fold":
      return mergeHostHideSnapshot({ behavior: "fold", isCollapsed: true, hasFakeFocus: true, isDigitKey: true });
    case "outside-pinned-fold":
      return mergeHostHideSnapshot({ behavior: "fold", isPinned: true, hasFakeFocus: true });
    default:
      return base;
  }
}

const here = dirname(fileURLToPath(import.meta.url));
const goldenPath = join(here, "hostHidePolicy.golden.json");
const golden = JSON.parse(readFileSync(goldenPath, "utf8")) as Golden;

const tsRuleIds = new Set(registeredRuleMeta().map((r) => r.id));
const csRuleIds = new Set(golden.rules.map((r) => r.Id));
const missingInTs = [...csRuleIds].filter((id) => !tsRuleIds.has(id));
const missingInCs = [...tsRuleIds].filter((id) => !csRuleIds.has(id));
if (missingInTs.length || missingInCs.length) {
  console.error("Rule id mismatch", { missingInTs, missingInCs });
  process.exit(1);
}

let failures = 0;
for (const c of golden.cases) {
  const trigger = triggerMap[c.trigger];
  if (!trigger) {
    console.error("Unknown trigger", c.trigger);
    failures += 1;
    continue;
  }
  const decision = evaluateHostHidePolicy(trigger, snapshotFor(c.id), 0);
  const window = windowMap[decision.windowAction];
  const fake = fakeMap[decision.fakeFocusAction];
  const key = keyMap[decision.keyboardRouting];
  const pathOk = decision.path.join(">") === c.path.join(">");
  if (window !== c.window || fake !== c.fake || key !== c.key || !pathOk) {
    console.error("Mismatch", c.id, {
      expected: { window: c.window, fake: c.fake, key: c.key, path: c.path },
      actual: { window, fake, key, path: decision.path }
    });
    failures += 1;
  }
}

if (failures > 0) {
  console.error(`hostHidePolicy parity failed: ${failures} case(s)`);
  process.exit(1);
}

console.log(`hostHidePolicy parity ok: ${golden.cases.length} cases, ${tsRuleIds.size} rules`);
