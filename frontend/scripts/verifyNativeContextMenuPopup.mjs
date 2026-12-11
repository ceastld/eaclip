// Run from frontend: node scripts/verifyNativeContextMenuPopup.mjs
// Execute the real source session bridge, Overlay/Popup hooks and Toast lease callbacks
// in isolated bundles. Virtual hooks/timers are not native mouse or focus evidence.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { build } from "esbuild";

async function compile(popupSource) {
const result = await build({
  stdin: {
    contents: `
      export * from "./src/core/nativeContextMenuPopup";
      export { ClipContextMenuOverlay } from "./src/ui/clipContextMenu";
      export { ContextMenuPopupPage } from "./src/ui/ContextMenuPopupPage";
      export { CopyToastClipActions } from "./src/ui/CopyToastClipActions";
      import { useState, useRef } from "react";
      import { useClipContextMenuDismiss, ClipContextMenuOverlay } from "./src/ui/clipContextMenu";
      export function MenuOwner(props) {
        const [menu, setMenu] = useState(props.menu);
        const menuRef = useRef(null);
        const onDismiss = () => { props.onDismiss(); setMenu(null); };
        useClipContextMenuDismiss(menu, onDismiss, menuRef);
        return ClipContextMenuOverlay({ menu, menuRef, onDismiss, ariaLabel: "owner menu" });
      }
    `,
    resolveDir: fileURLToPath(new URL("../", import.meta.url)), loader: "ts"
  },
  bundle: true, write: false, format: "iife", globalName: "popupModule", jsx: "automatic",
  define: { "import.meta.env.DEV": "false", "import.meta.env.PROD": "true", "import.meta.env": "{}" },
  plugins: [{
    name: "popup-session-fixture",
    setup(builder) {
      if (popupSource !== undefined) builder.onLoad({ filter: /ContextMenuPopupPage\.tsx$/ }, () => ({ contents: popupSource, loader: "tsx", resolveDir: fileURLToPath(new URL("../src/ui/", import.meta.url)) }));
      builder.onResolve({ filter: /^(react|react\/jsx-runtime|react-dom|react-router-dom)$/ }, args => ({ path: args.path, namespace: "fixture" }));
      builder.onResolve({ filter: /\/uiThemeMode$/ }, args => ({ path: "theme", namespace: "fixture" }));
      builder.onResolve({ filter: /\/apiClient$/ }, args => ({ path: "business-api", namespace: "fixture" }));
      builder.onLoad({ filter: /\.css$/ }, () => ({ contents: "", loader: "js" }));
      builder.onLoad({ filter: /.*/, namespace: "fixture" }, args => ({
        contents: args.path === "react" ? `
          export const useState = initial => globalThis.__hooks.useState(initial);
          export const useRef = initial => globalThis.__hooks.useRef(initial);
          export const useLayoutEffect = (callback, deps) => globalThis.__hooks.effect(callback, deps);
          export const useEffect = useLayoutEffect;
          export const useMemo = (callback, deps) => globalThis.__hooks.memo(callback, deps);
          export const useCallback = (callback, deps) => useMemo(() => callback, deps);
        ` : args.path === "react/jsx-runtime" ? `
          export const Fragment = "fragment";
          export const jsx = (type, props) => ({ type, props });
          export const jsxs = jsx;
        ` : args.path === "react-dom" ? `export const createPortal = child => child;`
          : args.path === "react-router-dom" ? `export const useLocation = () => globalThis.__route;`
          : args.path === "business-api" ? `export const clipApi = new Proxy({}, { get() { throw new Error("Business API is outside this lifecycle test"); } });`
          : `export const applyUiThemeModeToDocument = mode => document.documentElement.setAttribute("data-theme", mode);`,
        loader: "js"
      }));
    }
  }]
});
return result.outputFiles[0].text;
}
const compiled = await compile();
const nativeBootstrap = await readFile(new URL("../../host/src-tauri/src/context-menu-popup.js", import.meta.url), "utf8");
const plain = value => JSON.parse(JSON.stringify(value));
const deferred = () => { let resolve, reject; const promise = new Promise((a, b) => { resolve = a; reject = b; }); return { promise, resolve, reject }; };
const microtasks = async () => { await Promise.resolve(); await Promise.resolve(); await Promise.resolve(); };

function fixture({ tauri = true, capability = true, open, fit, pending, hidden = false, productionApi = false, dimensions = {}, source = compiled } = {}) {
  const calls = [], nativeCommands = [], warnings = [], events = new Map(), attributes = new Map([["data-theme", "dark"]]), classes = new Set(), styles = new Map();
  const storage = new Map(), effects = [], slots = [], frames = new Map(), observers = [];
  let sequence = 0, cursor = 0, dirty = false, component, props, tree;
  const same = (a, b) => a && b && a.length === b.length && a.every((x, i) => Object.is(x, b[i]));
  const hooks = {
    useState(initial) {
      const i = cursor++;
      if (!slots[i]) slots[i] = { value: typeof initial === "function" ? initial() : initial };
      const slot = slots[i];
      return [slot.value, update => {
        const value = typeof update === "function" ? update(slot.value) : update;
        if (!Object.is(value, slot.value)) { slot.value = value; dirty = true; }
      }];
    },
    useRef(initial) { return slots[cursor++] ??= { current: initial }; },
    memo(callback, deps) {
      const i = cursor++;
      if (!slots[i] || !same(slots[i].deps, deps)) slots[i] = { deps, value: callback() };
      return slots[i].value;
    },
    effect(callback, deps) {
      const i = cursor++;
      const slot = slots[i] ??= {};
      if (!same(slot.deps, deps)) { slot.deps = deps; effects.push({ slot, callback }); }
    }
  };
  const root = {
    getAttribute: key => attributes.get(key) ?? null,
    setAttribute: (key, value) => attributes.set(key, value),
    classList: { add: key => classes.add(key), remove: key => classes.delete(key), contains: key => classes.has(key) },
    style: { setProperty: (key, value) => styles.set(key, value), removeProperty: key => styles.delete(key) }
  };
  const element = {
    offsetWidth: 312, offsetHeight: 206, scrollHeight: 204, clientHeight: 204, children: [],
    style: { getPropertyValue: key => styles.get(key), setProperty: (key, value) => styles.set(key, value) },
    ...dimensions
  };
  const api = Object.fromEntries(["open", "close", "choose", "fit", "ready"].map(name => [name, (...args) => {
    calls.push({ name, args });
    if (name === "open" && open) return open(...args);
    if (name === "fit" && fit) return fit(...args);
    return Promise.resolve();
  }]));
  const window = {
    location: { hostname: "127.0.0.1", origin: "http://127.0.0.1:5280", search: "", pathname: "/overlay/copy-toast", port: "5280" },
    __INTELLITOOLS_HOST_BOOT__: { hostKind: tauri ? "tauri" : "csharp", apiPort: tauri ? 28965 : 28865 },
    __clipHostContextMenuPopup: capability ? api : undefined,
    __clipHostContextMenuPending: pending,
    innerWidth: 320, innerHeight: 240,
    matchMedia: () => ({ matches: false }),
    addEventListener(name, callback) { const set = events.get(name) ?? new Set(); set.add(callback); events.set(name, set); },
    removeEventListener(name, callback) { events.get(name)?.delete(callback); },
    requestAnimationFrame(callback) { const id = ++sequence; frames.set(id, callback); return id; },
    cancelAnimationFrame(id) { frames.delete(id); }
  };
  Object.defineProperty(window, "chrome", { get() { throw new Error("No C# transport access permitted"); } });
  if (productionApi) {
    window.location = { hostname: "tauri.localhost", origin: "http://tauri.localhost", search: "", pathname: "/overlay/context-menu", port: "" };
    window.__INTELLITOOLS_HOST_BOOT__.sourceWindowLabel = "context-menu";
    window.__clipHostContextMenuPopup = undefined;
    const methods = { context_menu_open: args => api.open(args.payload), context_menu_close: args => api.close(args.sessionId),
      context_menu_select: args => api.choose(args.sessionId, args.key), context_menu_resize: args => api.fit(args.sessionId, args.width, args.height), context_menu_ready: () => api.ready() };
    window.__TAURI_INTERNALS__ = { invoke(command, args) { nativeCommands.push({ command, args }); return methods[command](args); } };
  }
  const context = vm.createContext({
    window, document: { hidden, visibilityState: hidden ? "hidden" : "visible", documentElement: root, body: {}, addEventListener: window.addEventListener.bind(window), removeEventListener: window.removeEventListener.bind(window) }, __hooks: hooks, __route: { pathname: "/clipboard", search: "" },
    crypto: { randomUUID: () => `token-${++sequence}` },
    sessionStorage: { getItem: key => storage.get(key) ?? null, setItem: (key, value) => storage.set(key, value) },
    localStorage: { getItem: key => storage.get(key) ?? null, setItem: (key, value) => storage.set(key, value) },
    URL, URLSearchParams, queueMicrotask,
    navigator: { userAgent: "fixture" },
    console: { warn: (...args) => warnings.push(args) },
    fetch() { throw new Error("No HTTP requests permitted"); },
    ResizeObserver: class {
      constructor(callback) { this.callback = callback; observers.push(this); }
      observe() {} disconnect() { this.disconnected = true; }
    }
  });
  if (productionApi) vm.runInContext(nativeBootstrap, context);
  vm.runInContext(source, context);
  function assignRefs(node) {
    if (!node || typeof node !== "object") return;
    if (node.props?.ref) node.props.ref.current = element;
    const children = node.props?.children;
    for (const child of Array.isArray(children) ? children : [children]) assignRefs(child);
  }
  function settle() {
    for (let i = 0; dirty || effects.length; i++) {
      assert.ok(i < 20, "popup hook effects settle");
      if (dirty) { dirty = false; cursor = 0; tree = component(props); assignRefs(tree); }
      for (const { slot, callback } of effects.splice(0)) { slot.cleanup?.(); slot.cleanup = callback(); }
    }
  }
  return {
    module: context.popupModule, calls, nativeCommands, warnings, window, root, classes, attributes, observers, element,
    get tree() { return tree; },
    render(name, input) { component = context.popupModule[name]; props = input; dirty = true; settle(); },
    settle,
    route(pathname) { context.__route = { pathname, search: "" }; dirty = true; settle(); },
    event(name) { for (const callback of [...(events.get(name) ?? [])]) callback(); settle(); },
    frame() { if (hidden) return; for (const callback of [...frames.values()]) callback(); frames.clear(); },
    unmount() { for (const slot of slots) slot?.cleanup?.(); effects.length = 0; },
    deliver(detail) { window.__clipHostContextMenuDeliver?.(detail); settle(); },
    state(detail) { window.__clipHostContextMenuState?.(detail); settle(); }
  };
}

const menu = callback => ({
  x: 8, y: 8, maxHeight: 224, originX: 297.5, originY: 228.25,
  entries: [
    { kind: "label", key: "title", label: "Selected item" },
    { kind: "action", key: "copy", label: "Copy", layout: "tile", tileLabel: "Copy", icon: { path: "M0 0", viewWidth: 16, viewHeight: 16 }, onClick: callback },
    { kind: "separator", key: "gap" }
  ]
});
const popupState = (sessionId = "popup-1") => ({ sessionId, documentId: "document", point: [300, 230],
  entries: menu(() => {}).entries.map(({ onClick, ...entry }) => entry), theme: "dark", ariaLabel: "popup",
  workAreaWidthCss: 1920, workAreaHeightCss: 1080 });
const checks = [];

for (const mode of [{ tauri: false }, { capability: false }]) {
  const f = fixture(mode);
  assert.equal(f.module.openNativeContextMenuSession({ menu: menu(() => {}), ariaLabel: "fallback", onDismiss() {}, onFallback() {} }), null);
  f.render("ClipContextMenuOverlay", { menu: menu(() => {}), menuRef: { current: null }, ariaLabel: "fallback", onDismiss() {} });
  assert.ok(f.tree, "unsupported host retains the original DOM portal");
  assert.equal(f.calls.length, 0);
}
checks.push("browser/C# and unsupported native DOM fallback without native, HTTP or COM calls");

{
  const f = fixture();
  let chosen = 0, dismissed = 0, fallback = 0;
  const original = menu(() => chosen++);
  const session = f.module.openNativeContextMenuSession({ menu: original, ariaLabel: "clipboard", onDismiss: () => dismissed++, onFallback: () => fallback++ });
  const payload = f.calls[0].args[0];
  assert.deepEqual(plain(payload.point), [297.5, 228.25], "send pointer, not source-window clamped position");
  assert.equal(payload.entries[1].onClick, undefined);
  assert.equal(JSON.stringify(payload).includes("onClick"), false);
  original.originX = 1; original.entries[1].icon.path = "changed";
  assert.equal(payload.point[0], 297.5); assert.equal(payload.entries[1].icon.path, "M0 0");
  f.deliver({ ...payload, type: "select", documentId: "wrong", key: "copy" });
  f.deliver({ ...payload, type: "select", sessionId: "wrong", key: "copy" });
  f.deliver({ ...payload, type: "select", key: "unknown" });
  assert.equal(chosen, 0);
  const deliver = f.window.__clipHostContextMenuDeliver;
  const valid = { ...payload, type: "select", key: "copy" };
  deliver(valid); deliver(valid); session.dispose();
  assert.equal(chosen, 1); assert.equal(dismissed, 1); assert.equal(fallback, 0);
  assert.deepEqual(f.calls.filter(call => call.name === "close").map(call => call.args[0]), [session.sessionId]);
}
checks.push("serializable snapshot and exact session/document/known-key single callback consumption");

{
  const f = fixture();
  let chosen = 0, dismissed = 0;
  f.render("MenuOwner", { menu: menu(() => chosen++), onDismiss: () => dismissed++ });
  const payload = f.calls.find(call => call.name === "open").args[0];
  // A real mouse down in the separate WebView blurs the source before click.
  f.event("blur");
  assert.equal(dismissed, 0, "source blur must not retire the native selection callback");
  assert.equal(f.calls.filter(call => call.name === "close").length, 0);
  f.deliver({ ...payload, type: "select", key: "copy" });
  f.deliver({ ...payload, type: "select", key: "copy" });
  assert.equal(chosen, 1);
  assert.equal(dismissed, 1);
  f.unmount();
}
for (const mode of [{ tauri: false }, { capability: false }, {}]) {
  const f = fixture(mode);
  let dismissed = 0;
  f.render("MenuOwner", { menu: menu(() => assert.fail("dismissed action")), onDismiss: () => dismissed++ });
  const payload = f.calls.find(call => call.name === "open")?.args[0];
  if (payload) f.deliver({ ...payload, type: "fallback" });
  assert.ok(f.tree, "DOM menu remains available");
  f.event("blur");
  assert.equal(dismissed, 1, "DOM and native-fallback menus still close on blur");
  assert.equal(f.tree, null);
  f.unmount();
}
{
  const f = fixture();
  let dismissed = 0;
  f.render("MenuOwner", { menu: menu(() => assert.fail("dismissed action")), onDismiss: () => dismissed++ });
  const payload = f.calls.find(call => call.name === "open").args[0];
  f.event("blur");
  f.deliver({ ...payload, type: "dismiss" });
  assert.equal(dismissed, 1, "native outside-click/Escape result still retires the owner menu");
  f.deliver({ ...payload, type: "select", key: "copy" });
  f.unmount();
}
checks.push("real owner dismiss hook preserves native selection across source blur while DOM fallback and native dismissal still close");

{
  const firstOpen = deferred();
  let openCount = 0;
  const f = fixture({ open: () => ++openCount === 1 ? firstOpen.promise : Promise.resolve() });
  let staleFallback = 0, currentFallback = 0, dismiss = 0;
  const first = f.module.openNativeContextMenuSession({ menu: menu(() => assert.fail("stale callback")), ariaLabel: "old", onDismiss: () => dismiss++, onFallback: () => staleFallback++ });
  const oldDeliver = f.window.__clipHostContextMenuDeliver, oldPayload = f.calls[0].args[0];
  const second = f.module.openNativeContextMenuSession({ menu: menu(() => {}), ariaLabel: "new", onDismiss: () => dismiss++, onFallback: () => currentFallback++ });
  const newPayload = f.calls.findLast(call => call.name === "open").args[0];
  first.dispose(); oldDeliver({ ...oldPayload, type: "select", key: "copy" });
  assert.equal(f.calls.filter(call => call.name === "close" && call.args[0] === second.sessionId).length, 0);
  firstOpen.reject(new Error("late old open")); await microtasks();
  assert.equal(staleFallback, 0); assert.equal(currentFallback, 0); assert.equal(dismiss, 1);
  assert.equal(f.calls.filter(call => call.name === "close" && call.args[0] === second.sessionId).length, 0,
    "old rejected open cannot retire a newer successful session");
  f.deliver({ ...newPayload, type: "fallback" });
  assert.equal(currentFallback, 1);
}
checks.push("replacement, stale delivery, old cleanup and rejected open cannot replay retired callbacks");

{
  const f = fixture();
  let dismiss = 0, fallback = 0;
  const currentMenu = menu(() => assert.fail("native result after DOM fallback"));
  f.render("ClipContextMenuOverlay", { menu: currentMenu, menuRef: { current: null }, ariaLabel: "popup", onDismiss: () => dismiss++ });
  const payload = f.calls[0].args[0], savedDeliver = f.window.__clipHostContextMenuDeliver;
  assert.equal(f.tree, null);
  savedDeliver({ ...payload, type: "fallback" }); f.settle(); fallback++;
  assert.ok(f.tree, "native fit/load fallback restores the same DOM menu");
  savedDeliver({ ...payload, type: "select", key: "copy" });
  assert.equal(dismiss, 0); assert.equal(fallback, 1);
  assert.equal(f.calls.filter(call => call.name === "open").length, 1, "fallback must not immediately reopen native");
  f.route("/favorites");
  assert.equal(dismiss, 1, "SPA KeepAlive route closes source menu");
  f.unmount();
}
{
  const f = fixture();
  let dismiss = 0;
  f.render("ClipContextMenuOverlay", { menu: menu(() => {}), menuRef: { current: null }, ariaLabel: "popup", onDismiss: () => dismiss++ });
  f.route("/favorites");
  assert.equal(dismiss, 1);
  assert.deepEqual(f.calls.map(call => call.name), ["open", "close"], "route retires native before reopening hidden source");
  f.event("pagehide"); assert.equal(dismiss, 1);
  f.unmount();
}
{
  const f = fixture(); let dismiss = 0;
  f.module.openNativeContextMenuSession({ menu: menu(() => {}), ariaLabel: "popup", onDismiss: () => dismiss++, onFallback() {} });
  f.event("pagehide"); f.event("pagehide"); assert.equal(dismiss, 1);
}
checks.push("active-only native fallback, KeepAlive route retirement and pagehide idempotence");

{
  const f = fixture();
  f.attributes.set("data-theme", "auto"); f.attributes.set("data-system-theme", "light");
  let session = f.module.openNativeContextMenuSession({ menu: menu(() => {}), ariaLabel: "theme", onDismiss() {}, onFallback() {} });
  assert.equal(f.calls[0].args[0].theme, "light"); session.dispose();
  f.attributes.delete("data-system-theme"); f.window.matchMedia = () => ({ matches: true });
  session = f.module.openNativeContextMenuSession({ menu: menu(() => {}), ariaLabel: "theme", onDismiss() {}, onFallback() {} });
  assert.equal(f.calls.findLast(call => call.name === "open").args[0].theme, "light"); session.dispose();
  assert.deepEqual(plain(f.module.measureNativeContextMenuWindow(f.element, 1920, 1080)), { width: 328, height: 222 });
  assert.deepEqual(plain(f.module.measureNativeContextMenuWindow({ offsetWidth: 312, offsetHeight: 200, scrollHeight: 900, clientHeight: 198 }, 436, 600)), { width: 328, height: 600 });
}
checks.push("auto theme and natural fit with 16px shadow allowance capped only by screen work area");

{
  const state = popupState();
  const f = fixture({ pending: state });
  f.render("ContextMenuPopupPage", {});
  assert.ok(f.classes.has("cliphost-context-menu-popup"));
  assert.equal(f.calls[0].name, "ready", "state subscription consumes pending before ready");
  assert.ok(f.tree);
  assert.deepEqual(plain(f.calls.find(call => call.name === "fit").args), ["popup-1", 328, 222]);
  await microtasks();
  f.observers.at(-1).callback(); await microtasks();
  assert.equal(f.calls.filter(call => call.name === "fit").length, 1, "same layout is not re-sent");
  const oldButton = f.tree.props.children.props.entries.find(entry => entry.kind === "action");
  f.state({ ...state, sessionId: "popup-2", theme: "light" });
  oldButton.onClick();
  assert.equal(f.calls.filter(call => call.name === "choose").length, 0, "old rendered button cannot choose a new session");
  f.state(state);
  const currentButton = f.tree.props.children.props.entries.find(entry => entry.kind === "action");
  currentButton.onClick(); currentButton.onClick();
  assert.deepEqual(plain(f.calls.find(call => call.name === "choose").args), ["popup-2", "copy"]);
  assert.equal(f.calls.filter(call => call.name === "choose").length, 1);
  f.state(null);
  assert.equal(f.tree, null, "native dismissal clears the popup display");
  currentButton.onClick(); f.state({ ...state, sessionId: "popup-2" });
  assert.equal(f.tree, null, "dismissed token cannot be restored by late native state");
  assert.equal(f.calls.filter(call => call.name === "choose").length, 1);
  f.observers.at(-1).callback();
  f.unmount(); await microtasks(); f.frame();
  assert.equal(f.calls.filter(call => call.name === "fit").length, 2, "cleanup cancels queued old/new layout measurement");
  assert.equal(f.classes.has("cliphost-context-menu-popup"), false);
}
checks.push("actual popup hooks: pending/ready ordering, deduplicated fit, stale button/state rejection and cleanup");

{
  const options = { pending: popupState(), hidden: true, productionApi: true };
  const assertHiddenFirstFit = f => {
    f.render("ContextMenuPopupPage", {});
    assert.equal(f.nativeCommands.filter(call => call.command === "context_menu_resize").length, 1,
      "hidden popup must fit before any animation frame");
    assert.deepEqual(plain(f.nativeCommands.find(call => call.command === "context_menu_resize").args),
      { sessionId: "popup-1", width: 328, height: 222 });
  };
  const f = fixture(options);
  assertHiddenFirstFit(f);
  f.frame(); await microtasks();
  assert.equal(f.calls.filter(call => call.name === "fit").length, 1);
  f.element.offsetHeight = 220;
  f.observers.at(-1).callback(); f.observers.at(-1).callback();
  await microtasks();
  assert.deepEqual(plain(f.calls.filter(call => call.name === "fit").map(call => call.args)),
    [["popup-1", 328, 222], ["popup-1", 328, 236]], "hidden resize batches without waiting for animation frames");
  f.unmount();

  // Restore the released first-fit visibility dependency in an in-memory bundle.
  // The same production component assertion must detect the hidden-frame stall.
  const pageSource = await readFile(new URL("../src/ui/ContextMenuPopupPage.tsx", import.meta.url), "utf8");
  const baseline = pageSource.replace(/\n    fit\(\);(\r?\n    return \(\) => \{ cancelled = true; observer.disconnect\(\); \};)/,
    "\n    window.requestAnimationFrame(fit);$1");
  assert.notEqual(baseline, pageSource, "baseline replaces exactly the first layout measurement");
  const stalled = fixture({ ...options, source: await compile(baseline) });
  assert.throws(() => assertHiddenFirstFit(stalled), { code: "ERR_ASSERTION", message: /hidden popup must fit/ });
  stalled.frame(); await microtasks();
  assert.equal(stalled.calls.filter(call => call.name === "fit").length, 0, "suspended frames reproduce the released initialization deadlock");
  stalled.unmount();
}
checks.push("production popup component and native bootstrap fit while hidden with RAF suspended; in-memory RAF baseline fails the same assertion");

{
  const rejected = deferred(); let attempts = 0;
  const f = fixture({ pending: popupState(), hidden: true, productionApi: true,
    fit: () => ++attempts === 1 ? rejected.promise : Promise.resolve() });
  f.render("ContextMenuPopupPage", {});
  f.observers.at(-1).callback(); await microtasks();
  assert.equal(attempts, 1, "same-size in-flight fit is not duplicated");
  rejected.reject(new Error("first fit rejected")); await microtasks();
  assert.equal(f.warnings.length, 1);
  f.observers.at(-1).callback(); await microtasks();
  assert.equal(attempts, 2, "rejected first fit does not permanently deduplicate the same dimensions");
  f.observers.at(-1).callback(); await microtasks();
  assert.equal(attempts, 2, "successful retry is deduplicated");
  f.unmount();
}
{
  const old = deferred(), current = deferred();
  const f = fixture({ pending: popupState("old"), hidden: true, productionApi: true,
    fit: session => session === "old" ? old.promise : current.promise });
  f.render("ContextMenuPopupPage", {}); f.state(popupState("current"));
  old.reject(new Error("late old fit")); await microtasks();
  f.observers.at(-1).callback(); await microtasks();
  assert.equal(f.calls.filter(call => call.name === "fit").length, 2, "old failure cannot clear the new session's pending fit");
  assert.equal(f.warnings.length, 0, "retired fit failure is inert");
  current.resolve(); await microtasks();
  f.observers.at(-1).callback(); await microtasks();
  assert.equal(f.calls.filter(call => call.name === "fit").length, 2);
  f.unmount();
}
{
  const source = fixture(); let dismiss = 0;
  source.render("ClipContextMenuOverlay", { menu: menu(() => assert.fail("failed native fit must not run business action")),
    menuRef: { current: null }, ariaLabel: "popup", onDismiss: () => dismiss++ });
  const payload = source.calls[0].args[0];
  const popup = fixture({ hidden: true, productionApi: true,
    pending: { ...payload, workAreaWidthCss: 1920, workAreaHeightCss: 1080 },
    fit: () => Promise.resolve().then(() => {
      // Model native fit_failed's existing exact-session fallback delivery.
      source.deliver({ ...payload, type: "fallback" });
      popup.state(null);
      throw new Error("native fit failed");
    }) });
  popup.render("ContextMenuPopupPage", {}); await microtasks();
  assert.ok(source.tree, "matching fit failure restores the original DOM menu");
  assert.equal(popup.tree, null);
  assert.equal(source.calls.filter(call => call.name === "open").length, 1, "fallback cannot immediately reopen native");
  assert.equal(dismiss, 0);
  source.unmount(); popup.unmount();
}
checks.push("rejected fit retries without a permanent size lock; stale fit cannot clear a newer request; exact-session native failure restores DOM fallback");

{
  const f = fixture();
  const lease = [];
  let handlers;
  const props = { item: { id: "toast", kind: "TextClipItem", displayText: "plain text" }, onConsumed() { assert.fail("No business action requested"); },
    onBindChromeHandlers: value => { handlers = value; }, onContextMenuOpenChange: open => lease.push(open) };
  f.render("CopyToastClipActions", props);
  handlers.openContextMenu({ preventDefault() {}, stopPropagation() {}, clientX: 280, clientY: 210 }); f.settle();
  assert.deepEqual(lease, [true], "actual source component holds lease while native popup owns interaction");
  f.tree.props.children.find(child => child?.type?.name === "ClipContextMenuOverlay").props.onDismiss(); f.settle();
  assert.deepEqual(lease, [true, false], "source dismiss releases once");
  handlers.openContextMenu({ preventDefault() {}, stopPropagation() {}, clientX: 280, clientY: 210 }); f.settle();
  f.render("CopyToastClipActions", { ...props, isExiting: true });
  assert.deepEqual(lease, [true, false, true, false], "toast exit retires source menu and releases lease");
  f.unmount(); assert.equal(lease.length, 4);
}
checks.push("actual CopyToast source component holds/relinquishes menu lease and clears menu during exit");

// Reuse only the existing compile/fixture helpers, without importing/running its
// previous dismiss tests. The card and Provider are real; business children stubbed.
const toastUrl = new URL("verifyToastDismiss.mjs", import.meta.url);
const toastSource = await readFile(toastUrl, "utf8");
const compileHelper = toastSource.slice(toastSource.indexOf("async function compile("), toastSource.indexOf("\nconst compiled ="));
let fixtureHelper = toastSource.slice(toastSource.indexOf("function fixture("), toastSource.indexOf("\nconst clipItem ="));
fixtureHelper = fixtureHelper.replace("    consume(id) {", "    menu(id, open) { find(article(id), node => node.type === \"actions\").props.onContextMenuOpenChange(open); settle(); },\n    consume(id) {");
const toastHelpers = new Function("assert", "vm", "build", "readFile", "fileURLToPath", `${compileHelper.replaceAll("import.meta.url", JSON.stringify(toastUrl.href))}\n${fixtureHelper}\nreturn { compile, fixture };`)(assert, vm, build, readFile, fileURLToPath);
const toastCompiled = await toastHelpers.compile();
const clipItem = { id: "clip", kind: "text", displayText: "menu origin", title: "", summary: "" };
{
  const f = toastHelpers.fixture(toastCompiled);
  const id = f.show({ message: "menu", clipItem, placement: "bottom-right", durationMs: 1000 });
  f.advance(250); f.hover("bottom-right", id); f.menu(id, true); f.leave("bottom-right");
  f.advance(2000);
  assert.notEqual(f.records().find(record => record.id === id).phase, "exiting", "popup lease survives source pointerleave");
  f.menu(id, false); f.advance(749);
  assert.notEqual(f.records().find(record => record.id === id).phase, "exiting");
  f.advance(1); assert.equal(f.records().find(record => record.id === id).phase, "exiting");
}
{
  const f = toastHelpers.fixture(toastCompiled);
  const id = f.show({ message: "menu", clipItem, placement: "bottom-right", durationMs: 1000 });
  f.hover("bottom-right", id); f.menu(id, true); f.menu(id, false); f.advance(2000);
  assert.notEqual(f.records().find(record => record.id === id).phase, "exiting", "closing menu while still hovered must not resume");
  f.leave("bottom-right"); f.advance(1000); assert.equal(f.records().find(record => record.id === id).phase, "exiting");
}
{
  const f = toastHelpers.fixture(toastCompiled);
  const id = f.show({ message: "menu", clipItem, placement: "bottom-right", durationMs: 1000 });
  f.menu(id, true); f.close(id); f.menu(id, false); f.advance(500);
  assert.equal(f.records().some(record => record.id === id), false, "lease release cannot revive explicit exit");
}
checks.push("actual Provider/Card menu lease survives pointerleave, preserves hover and cannot revive explicit exit");

console.log(JSON.stringify({ status: "passed", checks, evidence: "Actual bundled bridge/Overlay/Popup/Provider/Card callbacks and production private Tauri bootstrap; virtual DOM dimensions, hooks, native invoke responses and timers, including suspended hidden-page animation frames; no native input, focus, geometry or production requests." }, null, 2));
