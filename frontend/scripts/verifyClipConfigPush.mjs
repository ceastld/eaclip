// Execute the production hook's config callbacks and subscription without a UI.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import ts from "typescript";

const source = ts.createSourceFile("useClipListSettings.ts",
  readFileSync(new URL("../src/core/useClipListSettings.ts", import.meta.url), "utf8"),
  ts.ScriptTarget.Latest, true);
const pieces = [];
function visit(node) {
  if (ts.isVariableDeclaration(node) && ["applyFromConfig", "beginConfigRead"].includes(node.name.getText(source))) {
    pieces.push(`globalThis.${node.getText(source)};`);
  }
  if (ts.isExpressionStatement(node) && node.getText(source).startsWith("useEffect(() => onBridgeEvent(\"clipConfigChanged\"")) {
    pieces.push(node.getText(source));
  }
  ts.forEachChild(node, visit);
}
visit(source);
assert.equal(pieces.length, 3);
const code = ts.transpileModule(pieces.join("\n"), {
  compilerOptions: { target: ts.ScriptTarget.ES2022 }
}).outputText;
const listeners = new Set();
function renderer() {
  const state = {}, cleanup = [];
  const context = vm.createContext({
    configPushRevisionRef: { current: 0 },
    useCallback: fn => fn,
    useEffect: fn => cleanup.push(fn()),
    onBridgeEvent(name, handler) {
      assert.equal(name, "clipConfigChanged");
      listeners.add(handler);
      return () => listeners.delete(handler);
    }
  });
  for (const name of ["ClipListExecuteMode", "SeparatePinnedUi", "ClipListImageHoverPreviewEnabled",
    "ClipListImagePreviewMaxHeightPx", "ClipListLayoutDensity", "AppearanceSlot", "CustomAppearance",
    "DismissBehavior", "EnableNoFocusMode", "UsingNumberKeyToPaste"]) {
    context[`set${name}`] = value => { state[name] = value; };
  }
  // Presentation normalization is outside this check; production callbacks and
  // push/read ordering remain intact, including the keyboard setting defaults.
  for (const name of ["normalizeClipListExecuteMode", "normalizeClipListImagePreviewMaxHeightPx",
    "normalizeClipListLayoutDensity", "appearanceSlotFromLegacyDisplayMode",
    "normalizeClipListCustomAppearance", "normalizeClipHostDismissBehavior"]) {
    context[name] = value => value;
  }
  vm.runInContext(code, context);
  return { state, beginRead: () => context.beginConfigRead(), close: () => cleanup.forEach(fn => fn()) };
}
const history = renderer(), favorites = renderer();
const initialHistory = history.beginRead(), initialFavorites = favorites.beginRead();
const publish = data => listeners.forEach(handler => handler(data));
publish(null);
publish({});
initialHistory({usingNumberKeyToPaste: true});
assert.equal(history.state.UsingNumberKeyToPaste, true);
publish({usingNumberKeyToPaste: false, enableNoFocusMode: true});
assert.equal(history.state.UsingNumberKeyToPaste, false);
assert.equal(favorites.state.UsingNumberKeyToPaste, false);
initialFavorites({usingNumberKeyToPaste: true});
assert.equal(favorites.state.UsingNumberKeyToPaste, false, "late initial read must not undo saved settings");
publish({usingNumberKeyToPaste: true, enableNoFocusMode: false});
assert.equal(history.state.UsingNumberKeyToPaste, true);
assert.equal(history.state.EnableNoFocusMode, false);
history.close();
publish({usingNumberKeyToPaste: false});
assert.equal(history.state.UsingNumberKeyToPaste, true, "unmounted page must unsubscribe");
assert.equal(favorites.state.UsingNumberKeyToPaste, false);
favorites.close();
assert.equal(listeners.size, 0);
console.log("Clip config push, disabled digits, late reads and unsubscribe checks passed");
