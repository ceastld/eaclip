// Run the production host API and selection functions without desktop input.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import ts from "typescript";

const source = ts.createSourceFile("ClipboardPage.tsx",
  readFileSync(process.argv[2] || new URL("../src/ui/ClipboardPage.tsx", import.meta.url), "utf8"),
  ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
const functions = new Set(["selectSingle", "selectRange", "moveActive", "handleArrowNavigation",
  "handleKeyboardPaste", "handleSpaceSequentialSelect", "toggleAt"]);
if (source.text.includes("function setSelectedIds(")) {
  for (const name of ["setSelectedIds", "setActiveIndex", "setAnchorIndex"]) functions.add(name);
}
const pieces = [];
let registration;
function visit(node) {
  if (ts.isFunctionDeclaration(node) && functions.has(node.name?.text)) pieces.push(node.getText(source));
  if (ts.isExpressionStatement(node)) {
    const text = node.getText(source);
    if (text.startsWith("useEffect(") && text.includes("w.__clipHostFakeFocusSearch = api")) registration = text;
    if (text.startsWith("dispatchNavigationKeyForHostRef.current =")) pieces.push(text);
  }
  ts.forEachChild(node, visit);
}
visit(source);
assert.equal(pieces.length, functions.size + 1);
assert.ok(registration);
const code = ts.transpileModule([...pieces, registration].join("\n"), {
  compilerOptions: { target: ts.ScriptTarget.ES2022 }
}).outputText;
// Passing a source path runs the pre-fix API baseline. Normal runs also execute
// the actual Tauri dispatch template, including its captured modifier argument.
const dispatch = process.argv[2] ? null : readFileSync(new URL(
  "../../host/src-tauri/src/clipboard-navigation.js", import.meta.url), "utf8");
function page(deferRender = false) {
  let cleanup;
  const pending = [];
  const update = (name, value) => {
    const apply = () => { c[name] = typeof value === "function" ? value(c[name]) : value; };
    if (deferRender) pending.push(apply); else apply();
  };
  const calls = { paste: [], focus: 0, chrome: 0 };
  const items = Array.from({ length: 6 }, (_, i) => ({ id: `item-${i}` }));
  const c = vm.createContext({
    window: {}, isClipboardRoute: true, pathname: "/clipboard", visibleItems: items,
    visibleItemsForHostRef: { current: items }, activeIndex: 2, anchorIndex: 2, selectedIds: ["item-2"],
    selectedIdsForHostRef: { current: ["item-2"] }, activeIndexForHostRef: { current: 2 }, anchorIndexForHostRef: { current: 2 },
    category: "default", baseFilters: ["default", "text", "image", "file"], getFilterKey: value => value,
    setCategory(value) { update("category", value); },
    clipInlineEditOpen: false, escapeLayerOpenRef: { current: false },
    skipClipArrowNavigationRef: { current: false }, clipInlineEditOpenForHostRef: { current: false },
    dispatchNavigationKeyForHostRef: { current() {} },
    setSelectedIds(value) { update("selectedIds", value); },
    setActiveIndex(value) { update("activeIndex", value); }, setAnchorIndex(value) { update("anchorIndex", value); },
    setSelectedIdsState(value) { update("selectedIds", value); },
    setActiveIndexState(value) { update("activeIndex", value); }, setAnchorIndexState(value) { update("anchorIndex", value); },
    invoke(fn) { return fn(); }, getExecutionSourceHandle: () => "selection-fixture",
    clipApi: { multiPaste(request) { calls.paste.push(JSON.parse(JSON.stringify(request))); } },
    postClipboardHostChrome() { calls.chrome++; },
    searchInputRef: { current: { focus() { calls.focus++; } } },
    useEffect(fn) { cleanup = fn(); }
  });
  vm.runInContext(code, c);
  const api = c.window.__clipHostFakeFocusSearch;
  return { c, api, calls, close: () => cleanup(),
    render: () => pending.splice(0).forEach(fn => fn()),
    key(key, shift = false) {
      if (dispatch) vm.runInContext(dispatch.replaceAll("__CLIPHOST_NAV_KEY__", JSON.stringify(key))
        .replaceAll("__CLIPHOST_NAV_SHIFT__", JSON.stringify(shift)), c);
      else api.dispatchNavigationKey(key, shift);
    },
    selected: () => Array.from(c.selectedIds) };
}
const passed = [], failures = [];
function check(name, fn) {
  try { fn(); passed.push(name); }
  catch (error) { failures.push({ name, error: error.message }); }
}
check("Shift arrows extend and shrink the same selection", () => {
  const r = page();
  r.key("ArrowDown", true); r.key("ArrowDown", true);
  assert.deepEqual(r.selected(), ["item-2", "item-3", "item-4"]);
  r.key("ArrowUp", true);
  assert.deepEqual(r.selected(), ["item-2", "item-3"]);
  r.key("ArrowUp", true); r.key("ArrowUp", true);
  assert.deepEqual(r.selected(), ["item-1", "item-2"]);
  assert.equal(r.c.anchorIndex, 2);
  assert.equal(r.calls.focus + r.calls.chrome, 0);
});
check("Shift Home and End retain the anchor", () => {
  const r = page(); r.key("Home", true);
  assert.deepEqual(r.selected(), ["item-0", "item-1", "item-2"]);
  r.key("End", true);
  assert.deepEqual(r.selected(), ["item-2", "item-3", "item-4", "item-5"]);
  assert.equal(r.c.anchorIndex, 2);
});
check("Enter pastes the full selected range through the production API", () => {
  const r = page(); r.key("ArrowDown", true); r.key("Enter");
  assert.deepEqual(r.calls.paste, [{ ids: ["item-2", "item-3"], mode: "selection", sourceHandle: "selection-fixture" }]);
});
check("Unmodified and legacy one-argument navigation select one item", () => {
  const r = page(); r.key("End", true); r.key("ArrowUp");
  assert.deepEqual(r.selected(), ["item-4"]);
  assert.equal(r.c.anchorIndex, 4);
  r.api.dispatchNavigationKey("Home"); assert.deepEqual(r.selected(), ["item-0"]);
  r.api.dispatchNavigationKey("End"); assert.deepEqual(r.selected(), ["item-5"]);
});
check("Modal, editing and stale page callbacks cannot change selection", () => {
  for (const block of ["escapeLayerOpenRef", "skipClipArrowNavigationRef", "clipInlineEditOpenForHostRef"]) {
    const r = page(); r.c[block].current = true;
    r.key("ArrowDown", true); r.key("End", true); r.key("Enter");
    assert.deepEqual(r.selected(), ["item-2"]); assert.equal(r.calls.paste.length, 0);
  }
  const r = page(); r.close(); r.api.dispatchNavigationKey("ArrowDown", true);
  assert.deepEqual(r.selected(), ["item-2"]);
});
check("Empty list and boundary navigation remain bounded", () => {
  const r = page(); r.key("End"); r.key("ArrowDown", true);
  assert.deepEqual(r.selected(), ["item-5"]);
  r.c.visibleItems = r.c.visibleItemsForHostRef.current = []; r.c.setSelectedIds([]);
  r.key("Home", true); r.key("End", true); r.key("ArrowDown", true); r.key("Enter");
  assert.deepEqual(r.selected(), []); assert.equal(r.calls.paste.length, 0);
});
check("Batched arrow keys preserve each movement before rendering", () => {
  const r = page(true);
  r.key("ArrowDown"); r.key("ArrowDown"); r.key("ArrowDown"); r.render();
  assert.deepEqual(r.selected(), ["item-5"]);
  r.key("ArrowUp"); r.key("ArrowUp"); r.render();
  assert.deepEqual(r.selected(), ["item-3"]);
});
check("Batched range selection and Enter paste the latest pending selection", () => {
  const r = page(true);
  r.key("ArrowDown", true); r.key("ArrowDown", true); r.key("ArrowUp", true);
  r.key("Enter"); r.render();
  assert.deepEqual(r.calls.paste[0].ids, ["item-2", "item-3"]);
  assert.deepEqual(r.selected(), ["item-2", "item-3"]);
  assert.equal(r.c.anchorIndex, 2);
});
check("Batched Space extends the selection and Home resets its anchor", () => {
  const r = page(true);
  r.key("Space"); r.key("Space"); r.key("Enter");
  assert.deepEqual(r.calls.paste[0].ids, ["item-2", "item-3", "item-4"]);
  r.key("Home"); r.key("ArrowDown", true); r.key("Enter"); r.render();
  assert.deepEqual(r.calls.paste[1].ids, ["item-0", "item-1"]);
  assert.deepEqual(r.selected(), ["item-0", "item-1"]);
  assert.equal(r.c.anchorIndex, 0);
});
check("Batched category arrows retain order and wrap around", () => {
  const r = page(true);
  r.key("ArrowRight"); r.key("ArrowRight"); r.key("ArrowRight"); r.render();
  assert.equal(r.c.category, "file");
  r.key("ArrowRight"); r.key("ArrowLeft"); r.render();
  assert.equal(r.c.category, "file");
});
console.log(JSON.stringify({ ok: failures.length === 0, passed, failures }, null, 2));
if (failures.length) process.exitCode = 1;
