// Execute the production menu builders and callbacks; never send desktop input.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import ts from "typescript";

const source = ts.createSourceFile("ClipboardPage.tsx",
  readFileSync(process.argv[2] || new URL("../src/ui/ClipboardPage.tsx", import.meta.url), "utf8"),
  ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
const names = new Set(["buildSelectionContextEntries", "onItemContextMenu",
  "openSelectionContextMenuFromKeyboard", "handleMultiPaste"]);
const pieces = [];
function visit(node) {
  if (ts.isFunctionDeclaration(node) && names.has(node.name?.text)) pieces.push(node.getText(source));
  ts.forEachChild(node, visit);
}
visit(source);
assert.equal(pieces.length, names.size);
const code = ts.transpileModule(pieces.join("\n"), {
  compilerOptions: { target: ts.ScriptTarget.ES2022 }
}).outputText;
function page(rendered = ["first"], pending = rendered) {
  const calls = { paste: [], copy: [], menu: null };
  const items = ["first", "second", "third"].map(id => ({ id, kind: "TextClipItem", summary: id }));
  const c = vm.createContext({
    selectedIds: [...rendered], activeIndex: 0, visibleItems: items,
    selectedIdsForHostRef: { current: [...pending] }, activeIndexForHostRef: { current: 1 },
    selectedItemMap: new Map(items.filter(item => rendered.includes(item.id)).map(item => [item.id, item])),
    pinOverlayStatus: {}, selectionSupportsPinOverlay: () => false,
    isTextLikeClipKind: kind => kind === "TextClipItem", clipInlineEditOpen: false,
    window: { innerWidth: 800, innerHeight: 600 }, listRef: { current: null },
    setSelectedIds(value) { c.selectedIdsForHostRef.current = [...value]; },
    setActiveIndex(value) { c.activeIndexForHostRef.current = value; }, setAnchorIndex() {},
    selectSingle(index) { c.setSelectedIds([items[index].id]); c.setActiveIndex(index); },
    setContextMenu() {},
    openContextMenuAt(_event, entries) { calls.menu = entries; },
    openContextMenuAtPoint(_x, _y, entries) { calls.menu = entries; },
    invoke: fn => fn(), getExecutionSourceHandle: () => "context-fixture",
    clipApi: { async multiPaste(request) { calls.paste.push(JSON.parse(JSON.stringify(request))); } },
    handleCopy(ids) { calls.copy.push([...ids]); }
  });
  vm.runInContext(code, c);
  return { c, calls,
    rightClick(index) { c.onItemContextMenu(index, { clientX: 20, clientY: 30 }); },
    click(key) {
      const entry = calls.menu.find(item => item.key === key);
      assert.ok(entry, `missing menu action ${key}`); entry.onClick();
    }
  };
}
const passed = [], failures = [];
function check(name, fn) {
  try { fn(); passed.push(name); }
  catch (error) { failures.push({ name, error: error.message }); }
}
check("Right-click paste targets the clicked row before selection renders", () => {
  const r = page(); r.rightClick(1); r.click("paste");
  assert.deepEqual(r.calls.paste, [{ ids: ["second"], mode: "selection", sourceHandle: "context-fixture" }]);
});
check("Keyboard menu uses the latest pending range", () => {
  const r = page(["first"], ["second", "third"]);
  r.c.openSelectionContextMenuFromKeyboard(); r.click("copy-only");
  assert.deepEqual(r.calls.copy, [["second", "third"]]);
});
check("Right-click within a pending range preserves the whole selection", () => {
  const r = page(["first"], ["third", "second"]); r.rightClick(1); r.click("copy-only");
  assert.deepEqual(r.calls.copy, [["third", "second"]]);
});
check("Paste variants retain the menu targets after later selection changes", () => {
  const r = page();
  r.calls.menu = r.c.buildSelectionContextEntries(["third", "second"]);
  r.c.selectedIdsForHostRef.current = ["first"];
  r.click("paste"); r.click("reverse-paste");
  assert.deepEqual(r.calls.paste.map(x => ({ ids: x.ids, mode: x.mode })), [
    { ids: ["third", "second"], mode: "selection" },
    { ids: ["third", "second"], mode: "descending" }
  ]);
});
check("Toolbar paste without explicit targets uses the current selection", () => {
  const r = page(["first"], ["second", "third"]);
  void r.c.handleMultiPaste("ascending");
  assert.deepEqual(r.calls.paste[0].ids, ["second", "third"]);
});
check("Invalid rows and empty keyboard lists do not create an actionable menu", () => {
  const r = page(); r.rightClick(-1); assert.equal(r.calls.menu, null);
  r.c.visibleItems = []; r.c.openSelectionContextMenuFromKeyboard();
  assert.equal(r.calls.menu, null); assert.equal(r.calls.paste.length, 0);
});
console.log(JSON.stringify({ ok: failures.length === 0, passed, failures }, null, 2));
if (failures.length) process.exitCode = 1;
