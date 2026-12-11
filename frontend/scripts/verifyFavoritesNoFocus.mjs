// Execute the real favorites host API and its list actions without desktop input.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import ts from "typescript";

const source = ts.createSourceFile("FavoritesPage.tsx",
  readFileSync(process.argv[2] || new URL("../src/ui/FavoritesPage.tsx", import.meta.url), "utf8"),
  ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
const pieces = [], functions = new Set([
  "cycleFavoriteCategory", "moveFavoriteListVertical", "handleFavoriteKeyboardPaste",
  "handleFavoriteNavigationKey"
]);
if (source.text.includes("function setFavoriteActiveIndex(")) functions.add("setFavoriteActiveIndex");
let registration;
function visit(node) {
  if (ts.isFunctionDeclaration(node) && functions.has(node.name?.text)) {
    pieces.push(node.getText(source));
  }
  if (ts.isExpressionStatement(node)) {
    const text = node.getText(source);
    if (text.startsWith("useEffect(") && text.includes("w.__clipHostFakeFocusSearch = api")) {
      assert.equal(registration, undefined, "one active host API registration");
      registration = text;
    }
    if (text.startsWith("dispatchFavoriteNavigationKeyForHostRef.current =")) pieces.push(text);
  }
  ts.forEachChild(node, visit);
}
visit(source);
assert.ok(registration);
const code = ts.transpileModule([...pieces, registration].join("\n"), {
  compilerOptions: { target: ts.ScriptTarget.ES2022 }
}).outputText;

function page(active = true, deferRender = false) {
  const calls = { paste: [], focus: 0, chrome: [], frames: [], query: "", category: "all" };
  let cleanup;
  const pending = [];
  const update = (name, value) => {
    const apply = () => {
      const previous = name === "query" ? calls.query : context[name];
      const next = typeof value === "function" ? value(previous) : value;
      if (name === "query" || name === "category") calls[name] = next;
      if (name !== "query") context[name] = next;
    };
    if (deferRender) pending.push(apply); else apply();
  };
  const input = { value: "fixture", focus() { calls.focus++; }, setSelectionRange() {} };
  const context = vm.createContext({
    window: {}, isFavoritesRoute: active, pathname: "/favorites",
    escapeLayerOpenRef: { current: false },
    dismissFavoriteEscapeLayersRef: { current: () => false },
    dispatchFavoriteNavigationKeyForHostRef: { current: () => {} },
    favoritesToolbarSearchRef: { current: input },
    visibleItems: [{ id: "first" }, { id: "second" }, { id: "folder", isFolder: true }],
    favoriteActiveIndex: -1, category: "all",
    favoriteActiveIndexForHostRef: { current: -1 },
    favoriteCategoryOptions: [{ key: "all" }, { key: "text" }, { key: "image" }],
    setQuery(value) { update("query", value); },
    setCategory(value) { update("category", value); },
    setFavoriteActiveIndex(value) { update("favoriteActiveIndex", value); },
    setFavoriteActiveIndexState(value) { update("favoriteActiveIndex", value); },
    handlePasteFavorite(item) { calls.paste.push(item.id); },
    postClipboardHostChrome(...args) { calls.chrome.push(args); },
    requestAnimationFrame(callback) { calls.frames.push(callback); },
    useEffect(callback) { cleanup = callback(); }
  });
  vm.runInContext(code, context);
  return { context, calls, api: context.window.__clipHostFakeFocusSearch,
    render: () => pending.splice(0).forEach(fn => fn()),
    close: () => cleanup?.(), frame: () => calls.frames.shift()?.() };
}

function verifyExistingLifecycle() {
const r = page();
for (const method of ["appendSearchChar", "backspaceSearch", "routeDigitKey", "focusSearchIme", "dispatchNavigationKey"]) {
  assert.equal(typeof r.api[method], "function", `Favorites drops the host command ${method}`);
}
r.api.appendSearchChar("a"); r.api.appendSearchChar("B"); r.api.routeDigitKey(3);
assert.equal(r.calls.query, "aB3");
r.api.backspaceSearch(); assert.equal(r.calls.query, "aB");
r.api.appendSearchChar(""); r.api.appendSearchChar("long");
assert.equal(r.calls.query, "aB");
r.api.dispatchNavigationKey("ArrowDown"); assert.equal(r.context.favoriteActiveIndex, 1);
r.api.dispatchNavigationKey("Enter"); assert.deepEqual(r.calls.paste, ["second"]);
r.api.dispatchNavigationKey("Home"); assert.equal(r.context.favoriteActiveIndex, 0);
r.api.dispatchNavigationKey("ArrowUp"); assert.equal(r.context.favoriteActiveIndex, 0);
r.api.dispatchNavigationKey("End"); assert.equal(r.context.favoriteActiveIndex, 2);
r.api.dispatchNavigationKey("Enter"); assert.deepEqual(r.calls.paste, ["second"], "folders are not pasted");
r.api.dispatchNavigationKey("ArrowRight"); assert.equal(r.calls.category, "text");
r.api.dispatchNavigationKey("ArrowLeft"); assert.equal(r.calls.category, "all");
assert.equal(r.calls.focus, 0); assert.equal(r.calls.chrome.length, 0, "navigation and typing must keep native focus");
r.context.escapeLayerOpenRef.current = true;
r.api.appendSearchChar("x"); r.api.routeDigitKey(4); r.api.backspaceSearch();
r.api.dispatchNavigationKey("Home"); r.api.dispatchNavigationKey("Enter"); r.api.focusSearchIme();
assert.equal(r.calls.query, "aB"); assert.equal(r.context.favoriteActiveIndex, 2);
assert.deepEqual(r.calls.paste, ["second"]); assert.equal(r.calls.chrome.length, 0);
r.context.escapeLayerOpenRef.current = false;
r.api.focusSearchIme();
assert.deepEqual(r.calls.chrome, [["/favorites", false, true]]);
r.frame(); r.frame(); assert.equal(r.calls.focus, 1);
r.context.visibleItems = []; r.context.setFavoriteActiveIndex(-1);
r.api.dispatchNavigationKey("Home"); r.api.dispatchNavigationKey("End");
r.api.dispatchNavigationKey("ArrowDown"); r.api.dispatchNavigationKey("Enter");
assert.equal(r.context.favoriteActiveIndex, -1); assert.deepEqual(r.calls.paste, ["second"]);
r.api.focusSearchIme(); r.close(); r.frame(); r.frame();
assert.equal(r.calls.focus, 1, "late focus must not activate a departed tab");
r.api.appendSearchChar("x"); assert.equal(r.calls.query, "aB", "stale API must not change a departed tab");
const replaced = page(); const replacement = {};
replaced.context.window.__clipHostFakeFocusSearch = replacement;
replaced.close(); assert.equal(replaced.context.window.__clipHostFakeFocusSearch, replacement);
assert.equal(page(false).api, undefined, "KeepAlive hidden favorites must not register");
}
const passed = [], failures = [];
function check(name, fn) {
  try { fn(); passed.push(name); }
  catch (error) { failures.push({ name, error: error.message }); }
}
check("Existing favorites search, navigation, paste and lifecycle", verifyExistingLifecycle);
check("Navigation immediately followed by Enter uses the pending active row", () => {
  const r = page(true, true);
  r.api.dispatchNavigationKey("Home"); r.api.dispatchNavigationKey("ArrowDown");
  r.api.dispatchNavigationKey("Enter"); r.render();
  assert.deepEqual(r.calls.paste, ["second"]);
  assert.equal(r.context.favoriteActiveIndex, 1);
  assert.equal(r.calls.focus + r.calls.chrome.length, 0);
});
check("Pending folder selection cannot paste the previously active item", () => {
  const r = page(true, true);
  r.api.dispatchNavigationKey("End"); r.api.dispatchNavigationKey("Enter"); r.render();
  assert.deepEqual(r.calls.paste, []);
  assert.equal(r.context.favoriteActiveIndex, 2);
});
check("Batched category changes retain every step and wrap around", () => {
  const r = page(true, true);
  r.api.dispatchNavigationKey("ArrowRight"); r.api.dispatchNavigationKey("ArrowRight"); r.render();
  assert.equal(r.calls.category, "image");
  r.api.dispatchNavigationKey("ArrowRight"); r.api.dispatchNavigationKey("ArrowLeft"); r.render();
  assert.equal(r.calls.category, "image");
});
check("Batched search and Backspace preserve input order without focus", () => {
  const r = page(true, true);
  r.api.appendSearchChar("a"); r.api.appendSearchChar("B"); r.api.routeDigitKey(3);
  r.api.backspaceSearch(); r.render(); assert.equal(r.calls.query, "aB");
  r.api.backspaceSearch(); r.api.backspaceSearch(); r.render(); assert.equal(r.calls.query, "");
  assert.equal(r.calls.focus + r.calls.chrome.length, 0); assert.deepEqual(r.calls.paste, []);
});
console.log(JSON.stringify({ ok: failures.length === 0, passed, failures }, null, 2));
if (failures.length) process.exitCode = 1;
