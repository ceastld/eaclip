// Exercise the production panel handler and Tauri dispatch with React updates
// queued until an explicit render. No desktop input or clipboard access.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import ts from "typescript";

const pageRaceOnly = process.argv.includes("--page-race-only");
const sourcePath = process.argv.slice(2).find(arg => !arg.startsWith("--"));
const source = ts.createSourceFile("PanelContent.tsx", readFileSync(
  sourcePath || new URL("../src/ui/PanelContent.tsx", import.meta.url), "utf8"
), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
if (pageRaceOnly) {
  await verifyPageRace(source);
} else {
const pieces = [];
let registration, reset;
function visit(node) {
  if (ts.isFunctionDeclaration(node) && ["toFavorItemDto", "setActiveIndex"].includes(node.name?.text)) {
    pieces.push(node.getText(source));
  }
  if (ts.isVariableStatement(node) && node.declarationList.declarations.some(
    declaration => ["selectSingle", "onItemActivate"].includes(declaration.name.getText(source))
  )) pieces.push(node.getText(source));
  if (ts.isExpressionStatement(node)) {
    const text = node.getText(source);
    if (text.startsWith("useEffect(") && text.includes("const handleHostNavigation")) registration = text;
    if (text.startsWith("useEffect(") && text.includes("setActiveIndex(-1);") && text.includes("page?.currentFavorId")) reset = text;
  }
  ts.forEachChild(node, visit);
}
visit(source);
assert.ok(registration && reset);
assert.equal(pieces.length, source.text.includes("function setActiveIndex(") ? 4 : 3);
const helpers = ts.createSourceFile("panelItemActivate.ts", readFileSync(new URL(
  "../src/ui/panelItemActivate.ts", import.meta.url), "utf8"), ts.ScriptTarget.Latest, true);
const normalize = helpers.statements.find(node => ts.isFunctionDeclaration(node) && node.name?.text === "normalizePanelItemClickAction");
assert.ok(normalize);
const compile = text => ts.transpileModule(text, { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
const code = compile([normalize.getText(helpers).replace(/^export /, ""), ...pieces, registration].join("\n"));
const dispatch = readFileSync(new URL("../../host/src-tauri/src/panel-navigation.js", import.meta.url), "utf8");

function fixture(activeIndex = 1, empty = false) {
  const calls = { pasted: [], folders: [], errors: [] };
  const pending = [], listeners = new Set(), cleanups = [];
  const items = empty ? [] : Array.from({ length: 6 }, (_, i) => ({
    id: `item-${i}`, title: `Item ${i}`, kind: i === 5 ? "Folder" : "Text", isFolder: i === 5, summary: "fixture"
  }));
  let c;
  const update = (name, value) => pending.push(() => {
    c[name] = typeof value === "function" ? value(c[name]) : value;
  });
  const root = {
    focus() {}, closest() { return null; },
    dispatchEvent(event) { event.target = root; for (const listener of listeners) listener(event); }
  };
  const typing = { closest() { return this; } };
  const layer = { closest() { return null; }, getClientRects() { return [{}]; } };
  const document = { hidden: false, activeElement: root, body: root,
    querySelector() { return root; }, querySelectorAll() { return document.layerOpen ? [layer] : []; } };
  c = vm.createContext({
    document, window: {
      addEventListener(type, listener) { assert.equal(type, "keydown"); listeners.add(listener); },
      removeEventListener(type, listener) { assert.equal(type, "keydown"); listeners.delete(listener); }
    },
    KeyboardEvent: class { constructor(type, args) { this.type = type; Object.assign(this, args); } preventDefault() {} },
    getComputedStyle: () => ({ visibility: "visible", display: "block" }),
    hostEmbed: true, favorId: "panel", folderId: null,
    panelItems: items, page: { appearance: { fileDefaultClickAction: "Paste", folderDefaultClickAction: "Open" } },
    activeIndex, activeIndexForHostRef: { current: activeIndex },
    selectedIds: activeIndex >= 0 && items[activeIndex] ? [items[activeIndex].id] : [], anchorIndex: activeIndex,
    setSelectedIds(value) { update("selectedIds", value); }, setAnchorIndex(value) { update("anchorIndex", value); },
    setActiveIndex(value) { update("activeIndex", value); }, setActiveIndexState(value) { update("activeIndex", value); },
    panelInvokeLockRef: { current: false }, setBusyId() {},
    setError(error) { if (error) calls.errors.push(error); },
    navigateFolder(id) { calls.folders.push(id); },
    loadPage() { throw Error("Unexpected reload"); },
    getExecutionSourceHandle: () => "receiver",
    clipApi: { async pasteFavorite(id, options) { calls.pasted.push({ id, ...options }); } },
    tryOpenPanelFavoriteLocally() { throw Error("Unexpected Open route"); },
    shouldRunPanelFavoriteViaPaste() { throw Error("Unexpected default route"); },
    useCallback: fn => fn,
    useEffect(fn) { const cleanup = fn(); if (cleanup) cleanups.push(cleanup); }
  });
  vm.runInContext(code, c);
  return { c, calls, document,
    key(key) { vm.runInContext(dispatch.replace("__CLIPHOST_PANEL_KEY__", JSON.stringify(key)), c); },
    render() { pending.splice(0).forEach(fn => fn()); },
    reset() { vm.runInContext(compile(reset), c); },
    select(index) { vm.runInContext(`selectSingle(${index})`, c); },
    close() { cleanups.forEach(fn => fn()); },
    edit() { document.activeElement = typing; }
  };
}
const passed = [], failures = [];
async function check(name, fn) {
  try { await fn(); passed.push(name); }
  catch (error) { failures.push({ name, error: error.message }); }
}
await check("Queued navigation and immediate Enter use the final row", async () => {
  const r = fixture();
  for (const key of ["Home", "ArrowDown", "ArrowRight", "ArrowDown", "ArrowLeft", "Enter"]) r.key(key);
  r.render();
  assert.equal(r.c.activeIndex, 2);
  assert.deepEqual(Array.from(r.c.selectedIds), ["item-2"]);
  assert.deepEqual(r.calls.pasted, [{ id: "item-2", sourceHandle: "receiver" }]);
  assert.deepEqual(r.calls.errors, []);
});
await check("End followed by Enter opens the folder without pasting the old row", () => {
  const r = fixture(); r.key("End"); r.key("Enter"); r.render();
  assert.deepEqual(r.calls.folders, ["item-5"]);
  assert.deepEqual(r.calls.pasted, []);
});
await check("Folder selection reset invalidates Enter before the next render", () => {
  const r = fixture(); r.reset(); r.key("Enter"); r.render();
  assert.equal(r.c.activeIndex, -1);
  assert.deepEqual(r.calls.pasted, []);
  assert.deepEqual(r.calls.folders, []);
});
await check("Pointer selection is visible to a following host Enter", () => {
  const r = fixture(); r.select(4); r.key("Enter"); r.render();
  assert.deepEqual(r.calls.pasted, [{ id: "item-4", sourceHandle: "receiver" }]);
});
await check("Typing, visible layers and hidden documents block native dispatch", () => {
  for (const block of [r => r.edit(), r => { r.document.layerOpen = true; }, r => { r.document.hidden = true; }]) {
    const r = fixture(); block(r); r.key("End"); r.key("Enter"); r.render();
    assert.equal(r.c.activeIndex, 1);
    assert.deepEqual(r.calls.pasted, []);
    assert.deepEqual(r.calls.folders, []);
  }
});
await check("Empty lists and an unmounted handler cannot execute", () => {
  const empty = fixture(-1, true), closed = fixture();
  closed.close();
  for (const r of [empty, closed]) {
    r.key("ArrowDown"); r.key("Enter"); r.render();
    assert.deepEqual(r.calls.pasted, []);
    assert.deepEqual(r.calls.folders, []);
  }
});
console.log(JSON.stringify({ ok: failures.length === 0, passed, failures }, null, 2));
process.exitCode = failures.length === 0 ? 0 : 1;
}

async function verifyPageRace(source) {
  const component = source.statements.find(node => ts.isFunctionDeclaration(node)
    && node.name?.text === "PanelContent");
  assert.ok(component?.body);
  const names = ["pageLifetimeRef", "pageMountedRef", "pageRequestSeqRef", "loadPage"];
  const found = new Set();
  const statements = component.body.statements.filter(node => {
    if (ts.isVariableStatement(node)) {
      const matched = node.declarationList.declarations.filter(declaration => names.includes(declaration.name.getText(source)));
      matched.forEach(declaration => found.add(declaration.name.getText(source)));
      return matched.length > 0;
    }
    return (ts.isIfStatement(node) && node.getText(source).includes("pageLifetimeRef.current ="))
      || (ts.isExpressionStatement(node) && node.getText(source).startsWith("useEffect(")
        && node.getText(source).includes("pageMountedRef.current = true;"));
  });
  assert.equal(found.size, names.length, "execute every production load hook and callback");
  assert.equal(statements.length, 6, "include the real directory transition and mount cleanup");
  const compile = text => ts.transpileModule(text, {
    compilerOptions: { target: ts.ScriptTarget.ES2022 }
  }).outputText;
  const code = compile(`function renderLoad(favorId, folderId) {\n${statements.map(node => node.getText(source)).join("\n")}\nreturn loadPage;\n}`);
  const chromeSource = ts.createSourceFile("panelHostChrome.ts", readFileSync(new URL(
    "../src/core/panelHostChrome.ts", import.meta.url), "utf8"), ts.ScriptTarget.Latest, true);
  const chromeFunctions = chromeSource.statements.filter(node => ts.isFunctionDeclaration(node)
    && ["postWebViewMessage", "postPanelHostChrome"].includes(node.name?.text));
  assert.equal(chromeFunctions.length, 2);
  const chromeCode = compile(chromeFunctions.map(node => node.getText(chromeSource).replace(/^export /, "")).join("\n"));
  const page = (id, title = id) => ({ title, currentFavorId: id, canGoBack: true, items: [{ id: `${id}-item` }] });

  function renderer(shared) {
    const refs = [], requests = [], pages = [], errors = [];
    let cursor = 0, cleanup, mounted = false;
    const context = vm.createContext({
      useRef(initial) {
        const index = cursor++;
        if (!refs[index]) refs[index] = { current: initial };
        return refs[index];
      },
      useCallback: callback => callback,
      useEffect(callback) { if (!mounted) { mounted = true; cleanup = callback(); } },
      setPage(data) { pages.push(data); }, setError(message) { errors.push(message); },
      postHostWebViewMessage(payload) { shared.messages.push(payload); },
      patchClipHostTitleBarSession(payload) { shared.titles.push(payload); },
      clipApi: { getPanelPage(favorId, folderId) {
        let resolve, reject;
        const promise = new Promise((done, fail) => { resolve = done; reject = fail; });
        requests.push({ favorId, folderId, resolve, reject });
        return promise;
      } }
    });
    vm.runInContext(chromeCode + "\n" + code, context);
    return {
      requests, pages, errors,
      render(favorId, folderId) { cursor = 0; return context.renderLoad(favorId, folderId); },
      unmount() { cleanup(); mounted = false; }
    };
  }

  // Real key remount: B loads first; both a success and an error from unmounted A
  // must remain silent, including document title and the native current-folder ID.
  {
    const shared = { messages: [], titles: [] };
    const old = renderer(shared), current = renderer(shared);
    const oldLoad = old.render("root", "A");
    const oldSuccess = oldLoad(), oldFailure = oldLoad();
    old.unmount();
    const currentLoad = current.render("root", "B");
    const currentReply = currentLoad();
    current.requests[0].resolve(page("B")); await currentReply;
    old.requests[0].resolve(page("A"));
    old.requests[1].reject(new Error("late A error"));
    await Promise.all([oldSuccess, oldFailure]);
    await oldLoad();
    assert.equal(old.requests.length, 2, "an unmounted callback cannot start another request");
    assert.equal(old.pages.length, 0);
    assert.ok(old.errors.every(message => message === ""));
    assert.equal(current.pages.at(-1).currentFavorId, "B");
    assert.equal(shared.messages.length, 1);
    assert.equal(shared.messages.at(-1).currentFolderId, "B");
    assert.equal(shared.titles.at(-1).title, "B");
  }

  // The same mounted instance may change directory; an old callback must neither
  // fetch A again nor invalidate B. Latest refresh wins over older success/error.
  {
    const shared = { messages: [], titles: [] };
    const view = renderer(shared);
    const oldLoad = view.render("root", "A");
    const oldReply = oldLoad();
    const currentLoad = view.render("root", "B");
    const currentReply = currentLoad();
    await oldLoad();
    assert.equal(view.requests.length, 2);
    view.requests[1].resolve(page("B")); await currentReply;
    view.requests[0].resolve(page("A")); await oldReply;
    const olderSuccess = currentLoad(), olderFailure = currentLoad(), newest = currentLoad();
    view.requests[4].resolve(page("B", "latest B")); await newest;
    view.requests[2].resolve(page("B", "old B"));
    view.requests[3].reject(new Error("old B refresh failed"));
    await Promise.all([olderSuccess, olderFailure]);
    assert.equal(view.pages.length, 2);
    assert.equal(view.pages.at(-1).title, "latest B");
    assert.ok(view.errors.every(message => message === ""));
    assert.equal(shared.messages.length, 2);
    assert.equal(shared.messages.at(-1).title, "latest B");
    assert.equal(shared.messages.at(-1).currentFolderId, "B");
    assert.equal(shared.titles.at(-1).title, "latest B");
  }
  console.log("Panel page delayed replies: 2 scenarios passed");
}
