// Exercise the real menu row handlers through React, without desktop input.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { build } from "esbuild";
import ts from "typescript";

if (process.argv.includes("--lifetime-only")) {
  const treeSource = await readFile(new URL("../src/ui/SuperMenuTree.tsx", import.meta.url), "utf8");
  const hubSource = await readFile(new URL("../src/ui/SuperHub.tsx", import.meta.url), "utf8");
  const passed = await verifyTreeLifetimes(treeSource) + await verifyHubLifetimes(hubSource);
  console.log(`Super Menu delayed replies: ${passed} scenarios passed`);
} else {

const compiled = await build({
  stdin: {
    contents: `
      import React from "react";
      import { renderToStaticMarkup } from "react-dom/server";
      import { SuperMenuColumnView } from "./src/ui/SuperMenuTree";
      export function renderColumn(props) {
        let tree;
        function Capture() { tree = SuperMenuColumnView(props); return null; }
        renderToStaticMarkup(React.createElement(Capture));
        return tree;
      }
    `,
    resolveDir: fileURLToPath(new URL("..", import.meta.url))
  },
  bundle: true, write: false, platform: "node", format: "iife", globalName: "menu",
  external: ["react", "react-dom/server", "react/jsx-runtime"],
  define: { "process.env.NODE_ENV": '"production"', "import.meta.env": '{"DEV":false,"PROD":true}' },
  plugins: [{
    name: "expose-menu-column-for-test",
    setup(builder) {
      builder.onLoad({ filter: /SuperMenuTree\.tsx$/ }, async ({ path }) => ({
        contents: await readFile(path, "utf8") + "\nexport { SuperMenuColumnView };",
        loader: "tsx"
      }));
    }
  }]
});
const context = vm.createContext({ require: createRequire(import.meta.url), console });
vm.runInContext(compiled.outputFiles[0].text, context);
function findRow(tree) {
  if (!tree || typeof tree !== "object") return null;
  if (tree.props?.role === "menuitem") return tree;
  for (const child of [tree.props?.children].flat(Infinity)) {
    const row = findRow(child);
    if (row) return row;
  }
  return null;
}
for (const enabled of [false, true]) {
  for (const hasContextMenu of [false, true]) {
    const calls = { open: 0, enter: 0, context: 0 };
    const row = findRow(context.menu.renderColumn({
      column: { items: [{ id: "saved-path", kind: "Command", title: "目录",
        isEnabled: enabled, hasContextMenu, invokeMode: "Invoke", payload: { path: "C:\\fixture" } }] },
      columnIndex: 0, activePath: [], style: {}, left: 0, top: 0, maxHeight: 400,
      onClickItem() { calls.open++; }, onEnterItem() { calls.enter++; },
      onContextItem() { calls.context++; }, onSetValue() {}, onLoadMore() {}
    }));
    assert.ok(row);
    assert.equal(row.props.disabled, !enabled && !hasContextMenu, "A saved unavailable row must receive right-clicks");
    assert.equal(row.props["aria-disabled"], enabled ? undefined : true);
    const event = { preventDefault() {}, stopPropagation() {}, currentTarget: {} };
    row.props.onClick(event);
    row.props.onDoubleClick(event);
    row.props.onMouseEnter(event);
    row.props.onContextMenu(event);
    assert.equal(calls.open, enabled ? 1 : 0, "The first click opens once; double-click must not execute it again");
    assert.equal(calls.enter, enabled ? 1 : 0);
    assert.equal(calls.context, hasContextMenu ? 1 : 0, "Context actions remain reachable independently of opening the path");
    const more = findElement(row, element => element.props?.className === "super-menu-item-chevron super-menu-item-chevron--ctx");
    if (hasContextMenu) {
      assert.equal(typeof more?.props.onClick, "function", "The more affordance must open its context menu");
      const moreEvent = { detail: 1, stopped: false,
        currentTarget: { closest(selector) { assert.equal(selector, "button"); return row; } },
        stopPropagation() { this.stopped = true; } };
      more.props.onClick(moreEvent);
      if (!moreEvent.stopped) row.props.onClick(event);
      assert.equal(moreEvent.stopped, true, "More must not bubble into the row's primary action");
      assert.equal(calls.open, enabled ? 1 : 0);
      assert.equal(calls.context, 2, "More remains available for disabled paths with a context menu");
    } else {
      assert.equal(more, null);
    }
  }
}
console.log("Super Menu unavailable-path context, primary click and double-click checks passed");

function findElement(tree, predicate) {
  if (!tree || typeof tree !== "object") return null;
  if (predicate(tree)) return tree;
  for (const child of [tree.props?.children].flat(Infinity)) {
    const found = findElement(child, predicate);
    if (found) return found;
  }
  return null;
}
for (const role of ["window", "window-group", "file", "opened-folder", "reopen"]) {
  const calls = { invoke: 0, expand: 0, context: 0 };
  const node = { id: `${role}-fixture`, role, kind: "Folder", title: role,
    hasChildren: true, hasContextMenu: true, invokeMode: "InvokeAndExpand",
    payload: role.startsWith("window") ? { windowHandle: 42 } : { path: "C:\\fixture" } };
  const row = findRow(context.menu.renderColumn({
    column: { items: [node] }, columnIndex: 0, activePath: [], style: {},
    left: 0, top: 0, maxHeight: 400,
    onClickItem(value) { assert.equal(value.id, node.id); calls.invoke++; },
    onEnterItem(index, value, element) {
      assert.equal(index, 0); assert.equal(value.id, node.id); assert.equal(element, row); calls.expand++;
    },
    onContextItem(index, value, element) {
      assert.equal(index, 0); assert.equal(value.id, node.id); assert.equal(element, row); calls.context++;
    },
    onSetValue() {}, onLoadMore() {}
  }));
  const event = detail => ({ detail, currentTarget: row, stopped: false,
    preventDefault() {}, stopPropagation() { this.stopped = true; } });
  row.props.onMouseEnter(event(0));
  assert.equal(calls.expand, 1, `${role}: hover still expands`);
  row.props.onContextMenu(event(0));
  assert.equal(calls.context, 1, `${role}: right-click still opens management`);
  // Browser event order for a physical double-click: click, click, dblclick.
  row.props.onClick(event(1));
  row.props.onClick(event(2));
  row.props.onDoubleClick(event(2));
  assert.equal(calls.invoke, 1, `${role}: a double-click executes only its first click`);
  const arrow = findElement(row, element => element.props?.className === "super-menu-item-chevron");
  assert.equal(typeof arrow?.props.onClick, "function", `${role}: disclosure must have its own handler`);
  const arrowEvent = event(1);
  arrowEvent.currentTarget = { closest(selector) { assert.equal(selector, "button"); return row; } };
  arrow.props.onClick(arrowEvent);
  if (!arrowEvent.stopped) row.props.onClick(event(1));
  assert.equal(arrowEvent.stopped, true, `${role}: disclosure cannot bubble into activation`);
  assert.equal(calls.invoke, 1);
  assert.equal(calls.expand, 2, `${role}: disclosure expands the row`);
  row.props.onClick(event(0));
  assert.equal(calls.invoke, 2, `${role}: keyboard-generated click still executes`);
}
for (const { role, invokeMode, payload, description } of [
  ...["window", "window-group", "favor-folder", "bookmark-folder"].map(role => ({ role, invokeMode: "None" })),
  ...["Expand", " expand ", " ExPaNd "].map(invokeMode => ({ role: "file-copy-more", invokeMode, payload: { path: "C:\\fixture" } })),
  { role: "recent-files", invokeMode: "None", payload: { path: "C:\\fixture" } },
  { role: "opened-folder", invokeMode: "None", description: "C:\\fixture" },
  ...[0, " nOnE "].map(invokeMode => ({ role: "file-container", invokeMode, payload: { path: "C:\\fixture" } }))
]) {
  const calls = { invoke: 0, expand: 0 };
  const row = findRow(context.menu.renderColumn({
    column: { items: [{ id: "expand-only", role, kind: "Folder", title: role,
      hasChildren: true, invokeMode, payload, description }] },
    columnIndex: 0, activePath: [], style: {}, left: 0, top: 0, maxHeight: 400,
    onClickItem() { calls.invoke++; }, onEnterItem() { calls.expand++; },
    onContextItem() {}, onSetValue() {}, onLoadMore() {}
  }));
  row.props.onClick({ detail: 1, currentTarget: row, stopPropagation() {} });
  assert.equal(calls.invoke, 0, `${role}: expand-only containers still honor their core contract`);
  assert.equal(calls.expand, 1);
}
for (const node of [
  { id: "legacy-folder-path", kind: "Folder", hasChildren: true, payload: { path: "C:\\fixture" } },
  { id: "legacy-folder-description", kind: "Folder", hasChildren: true, description: "C:\\fixture" },
  { id: "none-leaf", kind: "Command", invokeMode: "None" },
  { id: "zero-leaf", kind: "Command", invokeMode: 0 }
]) {
  const calls = { invoke: 0, expand: 0 };
  const row = findRow(context.menu.renderColumn({
    column: { items: [{ title: node.id, ...node }] }, columnIndex: 0, activePath: [], style: {},
    left: 0, top: 0, maxHeight: 400,
    onClickItem() { calls.invoke++; }, onEnterItem() { calls.expand++; },
    onContextItem() {}, onSetValue() {}, onLoadMore() {}
  }));
  row.props.onClick({ detail: 1, currentTarget: row, stopPropagation() {} });
  assert.equal(calls.invoke, 1, `${node.id}: legacy paths and leaf commands retain primary invocation`);
  assert.equal(calls.expand, 0);
}
console.log("Super Menu window/group, file, disclosure and double-click row event checks passed (20 scenarios)");
for (const kind of ["Command", "Folder"]) {
  for (const ctrlKey of [false, true]) {
    const captured = [];
    const row = findRow(context.menu.renderColumn({
      column: { items: [{ id: "ctrl-click", kind, title: kind,
        hasChildren: kind === "Folder", invokeMode: kind === "Folder" ? "InvokeAndExpand" : "Invoke" }] },
      columnIndex: 0, activePath: [], style: {}, left: 0, top: 0, maxHeight: 400,
      onClickItem(node, keepOpen) { captured.push(keepOpen); }, onEnterItem() {},
      onContextItem() {}, onSetValue() {}, onLoadMore() {}
    }));
    const event = { detail: 1, ctrlKey, stopPropagation() {} };
    row.props.onClick(event);
    event.ctrlKey = !ctrlKey;
    assert.deepEqual(captured, [ctrlKey], `${kind}: keep-open captures Ctrl from the accepted click`);
  }
}
console.log("Super Menu leaf/folder Ctrl capture checks passed (4 scenarios)");
}

function deferred() {
  let resolve, reject;
  const promise = new Promise((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
}

async function boundedWait(promise) {
  let timer;
  try {
    return await Promise.race([promise, new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Error("Menu callback did not reach its expected await")), 5000);
    })]);
  } finally { clearTimeout(timer); }
}

async function verifyTreeLifetimes(sourceText) {
  const source = ts.createSourceFile("SuperMenuTree.tsx", sourceText, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
  const component = source.statements.find(n => ts.isFunctionDeclaration(n) && n.name?.text === "SuperMenuTree");
  assert.ok(component?.body);
  const helpers = source.statements.filter(n => ts.isFunctionDeclaration(n)
    && ["canExpand", "measureRowAnchors", "patchRootItem"].includes(n.name?.text));
  assert.equal(helpers.length, 3);
  const names = new Set(["loadGenRef", "sessionLifetimeRef", "sessionLifetime", "isCurrentSession",
    "loadChildrenPage", "loadContext", "openChildColumn", "loadMoreChildren", "openContextColumn",
    "applyPatchedItem", "onSetValue", "onClickItem"]);
  const pieces = component.body.statements.filter(n => {
    if (ts.isVariableStatement(n)) {
      return n.declarationList.declarations.some(d => names.has(d.name.getText(source)));
    }
    const text = n.getText(source);
    return ts.isIfStatement(n) && text.includes("sessionLifetimeRef.current.sessionId")
      || ts.isExpressionStatement(n) && text.startsWith("useLayoutEffect(") && text.includes("sessionLifetime.mounted");
  });
  assert.equal(pieces.filter(ts.isVariableStatement).length, names.size);
  const code = ts.transpileModule([
    ...helpers.map(n => n.getText(source)),
    "function renderTree(session, columns) {",
    ...pieces.map(n => n.getText(source)),
    "return { onClickItem, onSetValue, openChildColumn, openContextColumn, loadMoreChildren }; }"
  ].join("\n"), { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;

  function fixture() {
    const refs = [], effects = [], pending = [];
    let refIndex = 0, effectIndex = 0;
    const calls = { dismissed: 0, status: [], patches: [], refreshes: 0 };
    const c = vm.createContext({
      USE_SUPER_MENU_MOCK: false,
      useRef(initial) { const i = refIndex++; return refs[i] ??= { current: initial }; },
      useCallback: fn => fn,
      useLayoutEffect(fn, deps) {
        const i = effectIndex++, old = effects[i];
        if (old && old.deps.length === deps.length && old.deps.every((d, j) => d === deps[j])) return;
        old?.cleanup?.(); effects[i] = { deps, cleanup: fn() };
      },
      setColumns(value) { c.columns = typeof value === "function" ? value(c.columns) : value; },
      setActivePath() {},
      onDismiss() { calls.dismissed++; },
      onStatus(message) { calls.status.push(message); },
      onSessionPatch(snapshot) { calls.patches.push(snapshot); },
      async onRefreshRoot() {
        calls.refreshes++; c.refreshEntered?.resolve();
        if (c.refreshWait) await c.refreshWait.promise;
      },
      menuApi: Object.fromEntries(["invoke", "setValue", "getChildren", "getContextMenu"].map(kind =>
        [kind, (sessionId, nodeId) => {
          const work = deferred(); pending.push({ ...work, kind, sessionId, nodeId }); return work.promise;
        }]))
    });
    vm.runInContext(code, c);
    const session = id => ({ sessionId: id, root: { items: [{ id: `${id}-row`, kind: "Command", title: id }] }, style: {} });
    return { c, calls, pending,
      render(id) {
        refIndex = effectIndex = 0; c.columns = [{ parentId: "", collection: "children", items: session(id).root.items }];
        return c.renderTree(session(id), c.columns);
      },
      close() { effects.forEach(effect => effect.cleanup?.()); }
    };
  }
  const row = { closest() { return null; }, offsetTop: 4, offsetHeight: 24 };
  const command = id => ({ id: `${id}-row`, kind: "Command", title: id, hasContextMenu: true });

  {
    const f = fixture(), old = f.render("A");
    const invoke = old.onClickItem(command("A"));
    const value = old.onSetValue(command("A"), 75);
    const context = old.openContextColumn(0, command("A"), row);
    const fresh = f.render("B"), currentColumns = f.c.columns;
    f.pending[0].resolve({ closeMenu: true, message: "old invoke", patchedItem: command("A"), refresh: "Root" });
    f.pending[1].resolve({ message: "old value", patchedItem: command("A") });
    f.pending[2].resolve({ items: [command("old context")], status: "Ready" });
    await Promise.all([invoke, value, context]);
    assert.equal(f.calls.dismissed, 0);
    assert.equal(f.calls.refreshes, 0);
    assert.equal(f.calls.patches.length, 0);
    assert.deepEqual(f.calls.status, []);
    assert.equal(f.c.columns, currentColumns);
    const live = fresh.onClickItem(command("B"));
    f.pending[3].resolve({ closeMenu: false, message: "current menu succeeded" });
    await live;
    assert.deepEqual(f.calls.status, ["current menu succeeded"]);
  }
  {
    const f = fixture(), current = f.render("A");
    const context = current.openContextColumn(0, command("A"), row);
    await current.openChildColumn(0, { id: "leaf", kind: "Command", title: "Leaf" }, row);
    f.pending[0].resolve({ items: [command("abandoned context")], status: "Ready" });
    await context;
    assert.equal(f.c.columns.length, 1, "A delayed context must not reopen after moving to a leaf");
    assert.deepEqual(f.calls.status, []);
  }
  {
    const f = fixture(), current = f.render("A");
    const invoke = current.onClickItem(command("A"));
    f.c.refreshWait = deferred();
    f.c.refreshEntered = deferred();
    f.pending[0].resolve({ closeMenu: true, refresh: "Root" });
    await boundedWait(f.c.refreshEntered.promise);
    assert.equal(f.calls.refreshes, 1);
    const fresh = f.render("B"); f.c.refreshWait.resolve(); await invoke;
    assert.equal(f.calls.dismissed, 0, "A root refresh that changed sessions must not dismiss its successor");
    const failure = fresh.onClickItem(command("B"));
    f.close(); f.pending[1].reject(new Error("late failure")); await failure;
    assert.ok(!f.calls.status.includes("late failure"));
  }
  for (const kind of ["Command", "Folder"]) {
    const f = fixture(), current = f.render("A");
    const node = { ...command("A"), kind, hasChildren: kind === "Folder" };
    const ctrl = current.onClickItem(node, true);
    f.pending[0].resolve({ closeMenu: true, message: "Ctrl action succeeded", patchedItem: node });
    await ctrl;
    assert.equal(f.calls.dismissed, 0, `${kind}: delayed close reply keeps the Ctrl-clicked menu`);
    assert.deepEqual(f.calls.status, ["Ctrl action succeeded"]);
    assert.equal(f.calls.patches.length, 1, "Keeping the menu also applies its current row patch");
    const failure = current.onClickItem(node, true);
    f.pending[1].reject(new Error("Ctrl action failed"));
    await failure;
    assert.equal(f.calls.dismissed, 0);
    assert.equal(f.calls.status.at(-1), "Ctrl action failed");
    const plain = current.onClickItem(node, false);
    f.pending[2].resolve({ closeMenu: true });
    await plain;
    assert.equal(f.calls.dismissed, 1, `${kind}: the next plain click closes normally`);
  }
  for (const retirement of ["closed", "new-category"]) {
    for (const succeeded of [false, true]) {
      const f = fixture(), current = f.render("A");
      const ctrl = current.onClickItem(command("A"), true);
      if (retirement === "closed") f.close();
      else f.render("B");
      const columns = f.c.columns;
      if (succeeded) f.pending[0].resolve({ closeMenu: true, message: "stale Ctrl action", patchedItem: command("A"), refresh: "Root" });
      else f.pending[0].reject(new Error("stale Ctrl failure"));
      await ctrl;
      assert.equal(f.calls.dismissed, 0, `${retirement}: old Ctrl reply cannot close another menu`);
      assert.equal(f.calls.refreshes, 0, `${retirement}: old Ctrl reply cannot reload/reopen the menu`);
      assert.equal(f.calls.patches.length, 0);
      assert.deepEqual(f.calls.status, []);
      assert.equal(f.c.columns, columns);
    }
  }
  return 9;
}

async function verifyHubLifetimes(sourceText) {
  const source = ts.createSourceFile("SuperHub.tsx", sourceText, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
  const topFunction = (name) => {
    const found = source.statements.find((statement) =>
      ts.isFunctionDeclaration(statement) && statement.name?.text === name);
    assert.ok(found, `SuperHub AST function missing: ${name}`);
    return found;
  };
  const component = topFunction("SuperHub");
  assert.ok(component.body, "SuperHub AST body missing");
  const statements = [...component.body.statements];
  const namedStatement = (nodes, name) => {
    const matches = nodes.filter((statement) => ts.isVariableStatement(statement) &&
      statement.declarationList.declarations.some((declaration) =>
        ts.isIdentifier(declaration.name) && declaration.name.text === name));
    assert.equal(matches.length, 1, `Expected one real declaration for ${name}`);
    return matches[0];
  };
  const containsIdentifier = (node, name) => {
    let found = false;
    const visit = (child) => {
      if (ts.isIdentifier(child) && child.text === name) found = true;
      ts.forEachChild(child, visit);
    };
    visit(node);
    return found;
  };
  const layoutEffects = statements.filter((statement) => ts.isExpressionStatement(statement) &&
    ts.isCallExpression(statement.expression) && ts.isIdentifier(statement.expression.expression) &&
    statement.expression.expression.text === "useLayoutEffect");
  const mountEffects = layoutEffects.filter((statement) => containsIdentifier(statement, "mountedRef"));
  const seedEffects = layoutEffects.filter((statement) => containsIdentifier(statement, "changeCategory") &&
    containsIdentifier(statement, "seedSession"));
  assert.equal(mountEffects.length, 1, "Expected the real mount/cleanup layout effect");
  assert.equal(seedEffects.length, 1, "Expected the real seed category layout effect");
  const seedGuards = statements.filter((statement) => ts.isIfStatement(statement) &&
    containsIdentifier(statement.expression, "seedSessionRef") &&
    containsIdentifier(statement.expression, "seedSession"));
  assert.equal(seedGuards.length, 1, "Expected the real render-time seed invalidation guard");
  const refNames = ["mountedRef", "lifetimeRef", "categoryRef", "seedSessionRef", "categoryRequestRef",
    "acceptedSessionRef", "selectedNodeRef"];
  const callbackNames = ["changeCategory", "isSessionOwnerCurrent", "captureSessionOwner",
    "applySessionForCategory", "loadCategory", "runNode", "activateWindow", "setOpacity",
    "dismissTree", "statusTree", "patchTreeSession", "refreshTree"];
  const selectedStatements = [...refNames, ...callbackNames].map((name) => namedStatement(statements, name));
  selectedStatements.push(namedStatement(statements, "treeOwner"), seedGuards[0], mountEffects[0], seedEffects[0]);
  const helperNames = ["classifyAction", "normalizeMenuAction", "inferCategoryFromRoot",
    "categoryForMenuAction", "resolveHubCategory"];
  const printer = ts.createPrinter();
  const helperSource = [namedStatement(source.statements, "CATEGORIES"), ...helperNames.map(topFunction)]
    .sort((a, b) => a.pos - b.pos).map((node) => {
      if (!ts.isFunctionDeclaration(node)) return node.getText(source);
      const plain = ts.factory.updateFunctionDeclaration(node,
        node.modifiers?.filter((modifier) => modifier.kind !== ts.SyntaxKind.ExportKeyword &&
          modifier.kind !== ts.SyntaxKind.DefaultKeyword), node.asteriskToken, node.name,
        node.typeParameters, node.parameters, node.type, node.body);
      return printer.printNode(ts.EmitHint.Unspecified, plain, source);
    }).join("\n");
  const renderSource = selectedStatements.sort((a, b) => a.pos - b.pos)
    .map((node) => node.getText(source)).join("\n");
  const program = `${helperSource}\n
    globalThis.__renderHub = function(view) {
      const { category, session, selected, seedSession } = view;
      ${renderSource}
      return { ${callbackNames.join(", ")}, refs: { ${refNames.join(", ")} } };
    };`;
  const compiled = ts.transpileModule(program, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
    reportDiagnostics: true
  });
  assert.equal((compiled.diagnostics ?? []).filter((item) => item.category === ts.DiagnosticCategory.Error).length,
    0, "Extracted SuperHub lifetime code must transpile");

  const makeNode = (id, title = id, extra = {}) => ({
    id, title, kind: "Command", role: "window", hasChildren: false, ...extra
  });
  const makeSession = (id, action = "window") => ({
    sessionId: id, action, message: `${id}:status`,
    root: { items: [makeNode(`${id}-selected`, action === "window" ? `前台 · ${id}` : id,
      { role: action === "window" ? "window" : action })] }
  });
  const toPlain = (value) => JSON.parse(JSON.stringify(value));
  function fixture(initial = {}) {
    const state = {
      category: "window", seedSession: null, session: null, selectedId: null,
      actions: [], busy: false, actionsBusy: false, ...initial
    };
    const statuses = [];
    const writes = [];
    let dismisses = 0;
    const calls = { create: [], invoke: [], value: [] };
    const issue = (kind, args) => {
      const pending = deferred();
      assert.ok(pending.promise && pending.resolve && pending.reject, "deferred() must expose promise/resolve/reject");
      const call = { args, ...pending };
      calls[kind].push(call);
      return pending.promise;
    };
    const setter = (key) => (value) => {
      state[key] = typeof value === "function" ? value(state[key]) : value;
      writes.push({ key, value: toPlain(state[key]) });
    };
    const hooks = {
      setCategory: setter("category"), setSession: setter("session"),
      setSelectedId: setter("selectedId"), setActions: setter("actions"),
      setBusy: setter("busy"), setActionsBusy: setter("actionsBusy"),
      onStatus: (message) => statuses.push(message), onDismiss: () => { dismisses += 1; }
    };
    const refs = [];
    const callbackSlots = [];
    const layoutSlots = [];
    let refCursor = 0;
    let callbackCursor = 0;
    let layoutCursor = 0;
    let pendingLayouts = [];
    const sameDeps = (a, b) => Array.isArray(a) && Array.isArray(b) && a.length === b.length &&
      a.every((value, index) => Object.is(value, b[index]));
    const context = vm.createContext({
      exports: {}, ...hooks, USE_SUPER_MENU_MOCK: false,
      buildSuperMenuDevPreviewSession: () => { throw new Error("The mock branch must not run"); },
      menuApi: {
        createSession: (...args) => issue("create", args),
        invoke: (...args) => issue("invoke", args),
        setValue: (...args) => issue("value", args)
      },
      useRef: (initialValue) => {
        const slot = refCursor++;
        if (!refs[slot]) refs[slot] = { current: initialValue };
        return refs[slot];
      },
      useCallback: (callback, deps) => {
        const slot = callbackCursor++;
        if (!callbackSlots[slot] || !sameDeps(callbackSlots[slot].deps, deps)) {
          callbackSlots[slot] = { callback, deps: [...deps] };
        }
        return callbackSlots[slot].callback;
      },
      useLayoutEffect: (effect, deps) => {
        const slot = layoutCursor++;
        if (!layoutSlots[slot] || !sameDeps(layoutSlots[slot].deps, deps)) {
          pendingLayouts.push({ slot, effect, deps: [...deps] });
        }
      }
    });
    vm.runInContext(compiled.outputText, context, { filename: "SuperHub.lifetimes.extracted.js" });
    const result = {
      state, calls, statuses, writes, hooks, callbacks: null,
      render(overrides = {}) {
        Object.assign(state, Object.fromEntries(Object.entries(overrides).filter(([key]) => key !== "selected")));
        refCursor = callbackCursor = layoutCursor = 0;
        pendingLayouts = [];
        const selected = Object.hasOwn(overrides, "selected") ? overrides.selected :
          (state.session?.root?.items ?? []).find((node) => node.id === state.selectedId) ?? null;
        result.callbacks = context.__renderHub({
          category: state.category, session: state.session, selected, seedSession: state.seedSession
        });
        for (const layout of pendingLayouts) {
          layoutSlots[layout.slot]?.cleanup?.();
          const cleanup = layout.effect();
          layoutSlots[layout.slot] = { deps: layout.deps, cleanup };
        }
        return result.callbacks;
      },
      unmount() {
        for (const layout of layoutSlots) layout?.cleanup?.();
        layoutSlots.length = 0;
      },
      snapshot() {
        return toPlain({ state, statuses, writes, dismisses,
          createCalls: calls.create.length, invokeCalls: calls.invoke.length, valueCalls: calls.value.length });
      },
      get dismisses() { return dismisses; }
    };
    result.render();
    return result;
  }
  const assertUnchanged = (before, after, message) => assert.deepEqual(after, before, message);
  const assertOldTreeRejected = async (f, oldTree, label) => {
    const before = f.snapshot();
    oldTree.dismissTree();
    oldTree.statusTree("stale tree status");
    oldTree.patchTreeSession({ ...makeSession(f.state.session?.sessionId ?? "old-window"), message: "stale tree patch" });
    await oldTree.refreshTree();
    assertUnchanged(before, f.snapshot(), label);
  };
  const settle = async (promise, call, outcome, result) => {
    if (outcome === "error") call.reject(new Error("old request failed"));
    else call.resolve(result);
    await promise;
  };
  const bootstrap = async () => {
    const seed = makeSession("old-window");
    const f = fixture({ seedSession: seed });
    await f.callbacks.loadCategory("window");
    f.render();
    return f;
  };
  let scenarios = 0;
  const scenario = async (label, work) => {
    try { await work(); }
    catch (error) { throw new Error(`SuperHub lifetime scenario failed: ${label}`, { cause: error }); }
    scenarios += 1;
  };

  for (const outcome of ["success", "error"]) {
    await scenario(`category switch suppresses old load ${outcome} and finally`, async () => {
      const f = fixture();
      const old = f.callbacks.loadCategory("window");
      const oldCall = f.calls.create[0];
      f.callbacks.changeCategory("file");
      f.render();
      const current = f.callbacks.loadCategory("file");
      const currentCall = f.calls.create[1];
      assert.equal(f.state.busy, true);
      f.hooks.setActions([makeNode("new-category-sentinel")]);
      const before = f.snapshot();
      await settle(old, oldCall, outcome, makeSession("stale-window"));
      assertUnchanged(before, f.snapshot(), "Old success/error/finally must not clear the current busy state or mutate UI");
      currentCall.resolve(makeSession("new-file", "file"));
      await current;
      f.render();
      assert.equal(f.state.session.sessionId, "new-file");
      assert.equal(f.state.selectedId, "new-file-selected");
      assert.equal(f.state.busy, false);
      assert.deepEqual(toPlain(f.state.actions), []);
      assert.equal(f.statuses.at(-1), "new-file:status");
    });
    await scenario(`later same-category load wins over old ${outcome}`, async () => {
      const f = fixture();
      const initial = f.callbacks.loadCategory("window");
      f.calls.create[0].resolve(makeSession("same-window"));
      await initial;
      f.render();
      const oldTree = f.callbacks;
      const old = f.callbacks.loadCategory("window");
      await assertOldTreeRejected(f, oldTree, "Same-ID reload pending must reject prior tree callbacks");
      const current = f.callbacks.loadCategory("window");
      const reloaded = { ...makeSession("same-window"), message: "new-window:status",
        root: { items: [makeNode("new-window-selected", "前台 · new-window")] } };
      f.calls.create[2].resolve(reloaded);
      await current;
      f.render();
      await assertOldTreeRejected(f, oldTree, "Same-ID accepted reload must retain the new request owner");
      f.hooks.setActions([makeNode("new-action")]);
      const before = f.snapshot();
      await settle(old, f.calls.create[1], outcome, makeSession("stale-window"));
      assertUnchanged(before, f.snapshot(), "A later request in the same category must remain accepted");
    });
  }

  await scenario("same-category seed object replacement invalidates old load", async () => {
    const f = fixture();
    const old = f.callbacks.loadCategory("window");
    const reopened = makeSession("reopened-window");
    f.render({ seedSession: reopened });
    await f.callbacks.loadCategory("window");
    f.render();
    const before = f.snapshot();
    f.calls.create[0].resolve(makeSession("stale-window"));
    await old;
    assertUnchanged(before, f.snapshot(), "A host seed reopen must invalidate previous load closures");
    assert.equal(f.state.session.sessionId, "reopened-window");
    const treeFixture = await bootstrap();
    const oldTree = treeFixture.callbacks;
    const sameIdSeed = { ...treeFixture.state.seedSession, message: "reopened same-ID seed" };
    treeFixture.render({ seedSession: sameIdSeed });
    await assertOldTreeRejected(treeFixture, oldTree, "Same-category same-ID new seed object must invalidate old tree callbacks during render");
    await treeFixture.callbacks.loadCategory("window");
    treeFixture.render();
    await assertOldTreeRejected(treeFixture, oldTree, "Old tree callbacks must remain rejected after same-ID seed acceptance");
    assert.equal(treeFixture.state.session.message, "reopened same-ID seed");
  });

  await scenario("unmount invalidates pending load and rejects later loading", async () => {
    const f = fixture();
    const old = f.callbacks.loadCategory("window");
    f.unmount();
    const before = f.snapshot();
    f.calls.create[0].reject(new Error("error after unmount"));
    await old;
    await f.callbacks.loadCategory("window");
    assertUnchanged(before, f.snapshot(), "Unmounted callbacks must perform no state writes or new requests");
  });

  const actionCases = [
    { name: "activateWindow", start: (f) => f.callbacks.activateWindow(), api: "invoke",
      result: { message: "stale activate", closeMenu: true } },
    { name: "runNode", start: (f) => f.callbacks.runNode(makeNode("close-old", "关闭窗口")), api: "invoke",
      result: { message: "stale run", closeMenu: true, patchedItem: makeNode("shared-action", "old patch") } },
    { name: "setOpacity", start: (f) => f.callbacks.setOpacity(makeNode("shared-action", "不透明度", { kind: "Value" }), 77),
      api: "value", result: { patchedItem: makeNode("shared-action", "old opacity patch", { kind: "Value" }) } }
  ];
  for (const action of actionCases) {
    for (const outcome of ["success", "error"]) {
      await scenario(`old-session ${action.name} ${outcome} cannot affect new category`, async () => {
        const f = await bootstrap();
        f.hooks.setActions([makeNode("old-action")]);
        f.hooks.setActionsBusy(true);
        const old = action.start(f);
        const oldCall = f.calls[action.api][0];
        assert.ok(oldCall, "An accepted current session must issue the original operation");
        assert.equal(oldCall.args[0], "old-window");
        f.callbacks.changeCategory("file");
        assert.equal(f.state.session, null, "Category change must synchronously clear the accepted session UI");
        assert.equal(f.state.selectedId, null);
        assert.deepEqual(toPlain(f.state.actions), []);
        assert.equal(f.state.actionsBusy, false);
        f.render();
        const current = f.callbacks.loadCategory("file");
        f.calls.create[0].resolve(makeSession("new-file", "file"));
        await current;
        f.render();
        f.hooks.setActions([makeNode("shared-action", "new category action")]);
        const before = f.snapshot();
        await settle(old, oldCall, outcome, action.result);
        assertUnchanged(before, f.snapshot(), "Old operation must not dismiss, report errors, patch, or refresh the new category");
      });
    }
  }

  await scenario("current activateWindow remains usable", async () => {
    const f = await bootstrap();
    const operation = f.callbacks.activateWindow();
    f.calls.invoke[0].resolve({});
    await operation;
    assert.equal(f.dismisses, 1);
    assert.equal(f.statuses.at(-1), `切换到：${f.state.session.root.items[0].title}`);
  });
  await scenario("current runNode retains status and action patch", async () => {
    const f = await bootstrap();
    const action = makeNode("current-check", "置顶", { kind: "Check", check: { isChecked: false } });
    const patch = { ...action, check: { isChecked: true } };
    f.hooks.setActions([action]);
    const operation = f.callbacks.runNode(action);
    f.calls.invoke[0].resolve({ message: "current operation succeeded", patchedItem: patch });
    await operation;
    assert.equal(f.statuses.at(-1), "current operation succeeded");
    assert.deepEqual(toPlain(f.state.actions), [patch]);
    assert.equal(f.dismisses, 0);
    f.render();
    f.callbacks.statusTree("current tree status");
    assert.equal(f.statuses.at(-1), "current tree status");
    const treePatch = { ...f.state.session, message: "current tree patch" };
    f.callbacks.patchTreeSession(treePatch);
    assert.equal(f.state.session.message, "current tree patch");
    f.render();
    await f.callbacks.refreshTree();
    f.render();
    assert.equal(f.state.session.sessionId, "old-window");
    f.callbacks.dismissTree();
    assert.equal(f.dismisses, 1, "Current tree callbacks must remain usable");
  });
  await scenario("current setOpacity retains action patch", async () => {
    const f = await bootstrap();
    const action = makeNode("current-opacity", "不透明度", { kind: "Value", value: { current: 255 } });
    const patch = { ...action, value: { current: 77 } };
    f.hooks.setActions([action]);
    const operation = f.callbacks.setOpacity(action, 77);
    assert.deepEqual(toPlain(f.calls.value[0].args[2]), { value: 77 });
    f.calls.value[0].resolve({ patchedItem: patch });
    await operation;
    assert.deepEqual(toPlain(f.state.actions), [patch]);
    assert.equal(f.dismisses, 0);
  });
  return scenarios;
}
