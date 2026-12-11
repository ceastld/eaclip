// Run the actual page, drawer, effects and input callbacks with delayed list RPCs.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import ts from "typescript";

function renderer(search) {
  const requests = [], modules = new Map();
  let active, params = new URLSearchParams(search);
  const hooks = {
    useState(initial) {
      const owner = active, index = owner.cursor++;
      const slot = owner.slots[index] ??= { value: typeof initial === "function" ? initial() : initial };
      slot.set ??= value => {
        const next = typeof value === "function" ? value(slot.value) : value;
        if (!Object.is(next, slot.value)) { slot.value = next; owner.dirty = true; }
      };
      return [slot.value, slot.set];
    },
    useRef(initial) {
      const index = active.cursor++;
      return active.slots[index] ??= { current: initial };
    },
    useMemo(factory, dependencies) {
      const index = active.cursor++, previous = active.slots[index];
      if (previous && dependencies.every((value, i) => Object.is(value, previous.dependencies[i]))) return previous.value;
      const slot = { value: factory(), dependencies };
      active.slots[index] = slot;
      return slot.value;
    },
    useCallback(callback, dependencies) { return hooks.useMemo(() => callback, dependencies); },
    useEffect(effect, dependencies) {
      const index = active.cursor++, previous = active.slots[index];
      if (previous && dependencies.every((value, i) => Object.is(value, previous.dependencies[i]))) return;
      const slot = { dependencies };
      active.slots[index] = slot;
      active.effects.push(() => { previous?.cleanup?.(); slot.cleanup = effect(); });
    }
  };
  const jsx = (type, props, key) => ({ type, props: props ?? {}, key });
  const api = { clipApi: {
    getTextActions: () => new Promise((resolve, reject) => requests.push({ resolve, reject })),
    deleteTextAction: async () => {}, upsertTextAction: async () => { throw Error("not part of route check"); }
  } };
  const setSearchParams = next => { params = new URLSearchParams(next); page.dirty = true; };
  const context = vm.createContext({ console, URLSearchParams, window: { confirm: () => true } });
  function load(relative) {
    if (modules.has(relative)) return modules.get(relative);
    const exports = {};
    modules.set(relative, exports);
    const code = ts.transpileModule(readFileSync(new URL(`../src/${relative}`, import.meta.url), "utf8"), {
      compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS, jsx: ts.JsxEmit.ReactJSX }
    }).outputText;
    const require = name => {
      if (name === "react") return hooks;
      if (name === "react/jsx-runtime") return { jsx, jsxs: jsx };
      if (name === "react-router-dom") return { useSearchParams: () => [params, setSearchParams] };
      if (name === "../core/apiClient") return api;
      if (name === "../core/textActionTypes") return load("core/textActionTypes.ts");
      if (name === "./TextActionEditorDrawer") return load("ui/TextActionEditorDrawer.tsx");
      throw Error(`fixture must support the real dependency ${name}`);
    };
    vm.runInContext(`(function(exports,require){${code}\n})`, context)(exports, require);
    return exports;
  }
  const Page = load("ui/MainHostTextActionSettingsPage.tsx").MainHostTextActionSettingsPage;
  const Drawer = load("ui/TextActionEditorDrawer.tsx").TextActionEditorDrawer;
  function runner(component) {
    return { slots: [], cursor: 0, effects: [], dirty: true, tree: null,
      render(props) {
        active = this; this.cursor = 0; this.dirty = false;
        this.tree = component(props); active = null;
        for (const effect of this.effects.splice(0)) effect();
      } };
  }
  const page = runner(Page), drawer = runner(Drawer);
  function nodes(node, predicate) {
    if (!node || typeof node !== "object") return [];
    if (Array.isArray(node)) return node.flatMap(child => nodes(child, predicate));
    return [...(predicate(node) ? [node] : []), ...nodes(node.props?.children, predicate)];
  }
  function flush() {
    for (let pass = 0; page.dirty || drawer.dirty; pass++) {
      assert.ok(pass < 30, "production effects must settle");
      const pageChanged = page.dirty;
      if (pageChanged) page.render();
      if (pageChanged || drawer.dirty) {
        const element = nodes(page.tree, node => node.type === Drawer)[0];
        assert.ok(element, "existing drawer stays mounted");
        drawer.render(element.props);
      }
    }
  }
  flush();
  return { requests, page, drawer, nodes, flush,
    get params() { return params; },
    get drawerProps() { return nodes(page.tree, node => node.type === Drawer)[0].props; },
    navigate(search) { params = new URLSearchParams(search); page.dirty = true; flush(); },
    async reply(index, actions) {
      requests[index].resolve({ actions, types: [], internalTypes: [], regexOptions: [] });
      await new Promise(setImmediate); flush();
    },
    title() { return nodes(drawer.tree, node => node.type === "input")[0]?.props.value; },
    editTitle(value) {
      nodes(drawer.tree, node => node.type === "input")[0].props.onChange({ target: { value } }); flush();
    }
  };
}

const action = (id, title) => ({ id, title, description: "", type: "Send", typeLabel: "发送文本",
  simulate: false, simulateDelay: 0, group: "", summary: title, needInput: false, data: { Text: title } });
const first = action("A & 中文", "First"), second = action("B", "Second");

// Exact decoded ID waits for data. A late refresh must preserve actual drawer input.
{
  const view = renderer(`actionId=${encodeURIComponent(first.id)}&keep=1`);
  assert.equal(view.drawerProps.open, false);
  await view.reply(0, [first, second]);
  assert.equal(view.drawerProps.action.id, first.id);
  assert.equal(view.title(), "First");
  assert.equal(view.params.toString(), "keep=1");
  view.editTitle("Continued user input");
  view.drawerProps.onSaved(first); view.flush(); // Production callback starts a list refresh.
  await view.reply(1, [action(first.id, "New server title"), second]);
  assert.equal(view.title(), "Continued user input");
  view.drawerProps.onClose(); view.flush();
  assert.equal(view.drawerProps.open, false, "consumed menu URL must not reopen the editor");
  view.navigate("create=1&keep=1");
  assert.equal(view.drawerProps.open, true);
  assert.equal(view.drawerProps.action, null);
  assert.equal(view.title(), "", "create uses the existing default draft");
  assert.equal(view.params.toString(), "keep=1");
  view.editTitle("New draft");
  view.drawerProps.onSaved(first); view.flush();
  await view.reply(2, [first, second]);
  assert.equal(view.title(), "New draft");
}

// Route changes during a pending load select the latest intent, never an arbitrary row.
{
  const view = renderer(`actionId=${encodeURIComponent(first.id)}`);
  view.navigate("actionId=B");
  await view.reply(0, [first, second]);
  assert.equal(view.drawerProps.action.id, "B");
  assert.equal(view.title(), "Second");
  view.navigate("actionId=missing&create=1");
  assert.equal(view.drawerProps.open, false);
  assert.equal(view.drawerProps.action, null);
  assert.ok(view.nodes(view.page.tree, node => node.props?.className === "main-host-data-alert is-error").length);
  assert.equal(view.params.toString(), "");
}

// The ordinary settings list keeps its current Add and Edit handlers.
{
  const view = renderer("");
  await view.reply(0, [first, second]);
  assert.equal(view.drawerProps.open, false);
  const edit = view.nodes(view.page.tree, node => node.type === "button" && node.props.children === "编辑")[1];
  edit.props.onClick(); view.flush();
  assert.equal(view.drawerProps.action.id, "B");
  view.drawerProps.onClose(); view.flush();
  const add = view.nodes(view.page.tree, node => node.type === "button" && node.props.children === "添加")[0];
  add.props.onClick(); view.flush();
  assert.equal(view.drawerProps.action, null);
  assert.equal(view.title(), "");
}
console.log("Text action menu routes and delayed drawer input: 3 scenarios passed");
