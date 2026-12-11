// Execute production host callbacks; no desktop input or clipboard writes.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import ts from "typescript";

const source = ts.createSourceFile("ClipboardPage.tsx",
  readFileSync(process.argv[2] || new URL("../src/ui/ClipboardPage.tsx", import.meta.url), "utf8"),
  ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
let registration, urlFocus, queryUpdate;
function visit(node) {
  if (ts.isFunctionDeclaration(node) && node.name?.text === "setQuery") queryUpdate = node.getText(source);
  if (ts.isExpressionStatement(node)) {
    const text = node.getText(source);
    if (text.startsWith("useEffect(")) {
      if (text.includes("w.__clipHostFakeFocusSearch = api")) registration = text;
      if (text.includes("rest.delete(hostToolbarFocusSearchParam)")) urlFocus = text;
    }
  }
  ts.forEachChild(node, visit);
}
visit(source);
assert.ok(registration); assert.ok(urlFocus); assert.ok(queryUpdate);
const code = ts.transpileModule([queryUpdate, registration, urlFocus].join("\n"), {
  compilerOptions: { target: ts.ScriptTarget.ES2022 }
}).outputText;
const digitScript = process.argv[2] ? null : readFileSync(new URL(
  "../../host/src-tauri/src/clipboard-digit.js", import.meta.url), "utf8");
function routeDigit(r, digit, repeat) {
  if (digitScript) vm.runInContext(digitScript.replaceAll("__CLIPHOST_DIGIT__", JSON.stringify(digit))
    .replaceAll("__CLIPHOST_DIGIT_REPEAT__", JSON.stringify(repeat)), r.context);
  else r.api.routeDigitKey(digit, repeat);
}

function page(active = true, requestFocus = false, deferQuery = false) {
  const calls = { paste: [], selection: [], navigation: [], menu: 0, focus: 0, chrome: [], frames: [] };
  const cleanups = [];
  const pendingQuery = [];
  let renderedQuery = "";
  const context = vm.createContext({
    window: {}, isClipboardRoute: active, pathname: "/clipboard", URLSearchParams,
    hostToolbarFocusSearchParam: "focusSearch",
    searchParams: new URLSearchParams(requestFocus ? "focusSearch=1&fixture=1" : ""),
    setSearchParams() {},
    escapeLayerOpenRef: { current: false }, skipClipArrowNavigationRef: { current: false },
    clipInlineEditOpenForHostRef: { current: false }, clipEditorOpenForHostRef: { current: false },
    pathnameForHostRef: { current: "/clipboard" }, usingNumberKeyToPasteRef: { current: true },
    latestQueryRef: { current: "" },
    setQueryForHostRef: { current(value) {
      context.setQuery(value);
    } },
    setQueryState(value) {
      if (deferQuery) { pendingQuery.push(value); return; }
      renderedQuery = typeof value === "function" ? value(renderedQuery) : value;
    },
    visibleItemsForHostRef: { current: Array.from({ length: 10 }, (_, i) => ({ id: `item-${i}` })) },
    selectedIdsForHostRef: { current: ["item-0", "item-1"] },
    dispatchNavigationKeyForHostRef: { current(key) { calls.navigation.push(key); } },
    openSelectionContextMenuFromKeyboardRef: { current() { calls.menu++; } },
    searchInputRef: { current: { value: "fixture", focus() { calls.focus++; }, setSelectionRange() {} } },
    setSelectedIds(ids) { calls.selection.push([...ids]); }, setActiveIndex() {}, setAnchorIndex() {},
    setError() {}, getExecutionSourceHandle: () => "fixture-handle",
    clipApi: { async multiPaste(value) { calls.paste.push(JSON.parse(JSON.stringify(value))); } },
    postClipboardHostChrome(...args) { calls.chrome.push(args); },
    requestAnimationFrame(callback) { calls.frames.push(callback); },
    useEffect(callback) { cleanups.push(callback()); }
  });
  vm.runInContext(code, context);
  return { context, calls, api: context.window.__clipHostFakeFocusSearch,
    commitQuery: () => {
      for (const update of pendingQuery.splice(0)) renderedQuery = typeof update === "function" ? update(renderedQuery) : update;
    },
    renderedQuery: () => renderedQuery,
    close: () => cleanups.forEach(cleanup => cleanup?.()),
    cleanupEffect: (index) => cleanups[index]?.(),
    frame: () => calls.frames.shift()?.() };
}
function invokeListCommands(r) {
  r.api.appendSearchChar("x"); r.api.backspaceSearch(); r.api.routeDigitKey(2);
  r.api.pasteByVisibleSlot(3); r.api.dispatchNavigationKey("Enter");
  r.api.runMultiSelectToolbarAction("ascending"); r.api.runMultiSelectToolbarAction("clear");
  r.api.openSelectionContextMenu(); r.api.focusSearch(); r.api.focusSearchIme();
}
function actions(r) {
  const { frames, ...value } = r.calls;
  return JSON.stringify({ ...value, query: r.context.latestQueryRef.current });
}
const failures = [], passed = [];
function check(name, run) {
  try { run(); passed.push(name); }
  catch (error) { failures.push({ name, error: error.message }); }
}

check("Typing and navigation keep native focus", () => {
  const r = page();
  r.api.appendSearchChar("a"); r.api.routeDigitKey(3); r.api.backspaceSearch();
  r.api.dispatchNavigationKey("ArrowDown");
  assert.equal(r.context.latestQueryRef.current, "a");
  assert.deepEqual(r.calls.navigation, ["ArrowDown"]);
  assert.equal(r.calls.focus, 0); assert.equal(r.calls.chrome.length, 0); assert.equal(r.calls.paste.length, 0);
});
check("Batched search digits use the latest query before React renders", () => {
  const r = page(true, false, true);
  r.api.appendSearchChar("a"); routeDigit(r, 1, false);
  assert.equal(r.context.latestQueryRef.current, "a1");
  assert.equal(r.renderedQuery(), "", "the fixture must keep React rendering deferred");
  assert.equal(r.calls.paste.length, 0, "a digit following a letter must search, not paste");
  r.api.backspaceSearch(); routeDigit(r, 2, false);
  assert.equal(r.context.latestQueryRef.current, "a2", "the digit must read the query after Backspace");
  assert.equal(r.calls.paste.length, 0);
  r.context.setQuery("b"); r.api.appendSearchChar("c"); r.commitQuery();
  assert.equal(r.context.latestQueryRef.current, "bc");
  assert.equal(r.renderedQuery(), "bc", "older queued updates must not overwrite a newer toolbar value");
  r.api.backspaceSearch(); r.api.backspaceSearch(); routeDigit(r, 3, false);
  assert.deepEqual(r.calls.paste[0].ids, ["item-2"], "a digit must still paste after the query becomes empty");
  r.commitQuery(); assert.equal(r.renderedQuery(), "");
  r.context.usingNumberKeyToPasteRef.current = false;
  routeDigit(r, 4, false); r.commitQuery();
  assert.equal(r.renderedQuery(), "4"); assert.equal(r.calls.paste.length, 1);
});
check("Digit paste keeps existing configuration and visible-slot behavior", () => {
  const r = page(); r.api.routeDigitKey(0);
  assert.deepEqual(r.calls.paste[0].ids, ["item-9"]);
  r.context.latestQueryRef.current = "a"; r.api.routeDigitKey(2);
  assert.equal(r.context.latestQueryRef.current, "a2"); assert.equal(r.calls.paste.length, 1);
  r.context.latestQueryRef.current = ""; r.context.usingNumberKeyToPasteRef.current = false;
  r.api.routeDigitKey(5); assert.equal(r.context.latestQueryRef.current, "5");
  assert.equal(r.calls.paste.length, 1);
});
check("Held digit pastes once but still repeats while searching", () => {
  const r = page(); routeDigit(r, 2, false);
  routeDigit(r, 2, true); routeDigit(r, 2, true);
  assert.equal(r.calls.paste.length, 1, "auto-repeat pasted the same slot again");
  routeDigit(r, 2, false);
  assert.equal(r.calls.paste.length, 2, "a new key press must paste again");
  r.context.latestQueryRef.current = "a";
  routeDigit(r, 2, false); routeDigit(r, 2, true);
  assert.equal(r.context.latestQueryRef.current, "a22");
  r.context.latestQueryRef.current = "";
  r.context.usingNumberKeyToPasteRef.current = false;
  routeDigit(r, 0, false); routeDigit(r, 0, true);
  assert.equal(r.context.latestQueryRef.current, "00");
  assert.equal(r.calls.paste.length, 2);
});
check("Batched Backspace removes every requested character", () => {
  const r = page(true, false, true);
  r.context.latestQueryRef.current = "333";
  r.api.backspaceSearch(); r.api.backspaceSearch(); r.api.backspaceSearch();
  r.commitQuery();
  assert.equal(r.context.latestQueryRef.current, "", "batched Backspace read a stale query");
  r.api.backspaceSearch(); r.commitQuery();
  assert.equal(r.context.latestQueryRef.current, "");
  assert.equal(r.calls.focus, 0); assert.equal(r.calls.paste.length, 0);
});
check("Backspace consumes pending search input in order before rendering", () => {
  const r = page(true, false, true);
  r.api.appendSearchChar("a"); r.api.appendSearchChar("b");
  r.api.backspaceSearch(); r.api.appendSearchChar("c");
  r.commitQuery();
  assert.equal(r.context.latestQueryRef.current, "ac", "backspace skipped queued search input");
  r.context.escapeLayerOpenRef.current = true;
  r.api.backspaceSearch(); r.commitQuery();
  assert.equal(r.context.latestQueryRef.current, "ac", "open layer must retain its input");
  assert.equal(r.calls.focus, 0); assert.equal(r.calls.paste.length, 0);
});
check("All page layers including FIFO block list commands and search focus", () => {
  const r = page(); r.context.escapeLayerOpenRef.current = true;
  const before = actions(r); invokeListCommands(r);
  assert.equal(actions(r), before, "an open page layer must protect its input");
});
check("Departed page cannot change search, paste, selection or focus", () => {
  const r = page(); r.close(); const before = actions(r); invokeListCommands(r);
  assert.equal(actions(r), before, "stale host callbacks must do nothing");
});
check("Cleanup preserves the newly registered page API", () => {
  const r = page(); const replacement = {};
  r.context.window.__clipHostFakeFocusSearch = replacement; r.close();
  assert.equal(r.context.window.__clipHostFakeFocusSearch, replacement);
});
check("Explicit search focus runs only for the active page", () => {
  const r = page(); r.api.focusSearchIme();
  assert.deepEqual(r.calls.chrome, [["/clipboard", false, true]]);
  r.frame(); r.frame(); assert.equal(r.calls.focus, 1);
  r.api.focusSearch(); r.context.window.__clipHostFakeFocusSearch = {};
  r.frame(); r.frame(); assert.equal(r.calls.focus, 1, "late focus must not enter a departed page");
});
check("A popup opened during deferred focus keeps its focus", () => {
  const r = page(); r.api.focusSearch(); r.frame();
  r.context.escapeLayerOpenRef.current = true; r.frame();
  assert.equal(r.calls.focus, 0);
});
check("URL search focus is cancelled when its page is departed", () => {
  const r = page(true, true);
  assert.deepEqual(r.calls.chrome, [["/clipboard?fixture=1", false, true]]);
  r.close(); r.frame(); r.frame(); assert.equal(r.calls.focus, 0);
});
check("Consuming the URL focus parameter does not cancel an active page focus", () => {
  const r = page(true, true); r.cleanupEffect(1);
  r.frame(); r.frame(); assert.equal(r.calls.focus, 1);
});
check("Hidden KeepAlive page does not register or request focus", () => {
  const r = page(false, true); assert.equal(r.api, undefined); assert.equal(r.calls.chrome.length, 0);
});
console.log(JSON.stringify({ ok: failures.length === 0, passed, failures }, null, 2));
if (failures.length) process.exitCode = 1;
