// Run from frontend: node scripts/verifyToastDismiss.mjs
// Actual Provider/Viewport/Card/bridge callbacks with virtual React hooks/timers.
// This sends no native mouse input and never opens a real HTTP connection.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { build } from "esbuild";

async function compile({ baseline = false, passiveBaseline = false } = {}) {
  const result = await build({
    stdin: {
      contents: 'export { ToastProvider } from "./src/ui/ToastHost";',
      resolveDir: fileURLToPath(new URL("../", import.meta.url)), loader: "ts"
    },
    bundle: true, write: false, format: "iife", globalName: "toastModule", jsx: "automatic",
    define: { "import.meta.env.DEV": "false", "import.meta.env.PROD": "true", "import.meta.env": "{}" },
    plugins: [{
      name: "toast-render-fixture",
      setup(builder) {
        builder.onResolve({ filter: /^(react|react\/jsx-runtime|react-dom)$/ }, args => ({ path: args.path, namespace: "fixture" }));
        // Keep the actual ToastClipItemCard, but its business/preview children do
        // not need image loading, menus or native paste to exercise the X callback.
        builder.onResolve({ filter: /\/((ClipListItemPreviewRow)|(CopyToastClipActions))$/ }, args => ({ path: args.path, namespace: "fixture" }));
        builder.onLoad({ filter: /.*/, namespace: "fixture" }, args => ({
          contents: args.path === "react" ? `
            export const createContext = value => ({ value, Provider: "context-provider" });
            export const useContext = context => context.value;
            export const useState = initial => globalThis.__hooks.useState(initial);
            export const useRef = initial => globalThis.__hooks.useRef(initial);
            export const useEffect = (callback, deps) => globalThis.__hooks.useEffect(callback, deps, "passive");
            export const useLayoutEffect = (callback, deps) => globalThis.__hooks.useEffect(callback, deps, "layout");
            export const useMemo = (callback, deps) => globalThis.__hooks.useMemo(callback, deps);
            export const useCallback = (callback, deps) => globalThis.__hooks.useMemo(() => callback, deps);
          ` : args.path === "react/jsx-runtime" ? `
            export const Fragment = "fragment";
            export const jsx = (type, props) => ({ type, props });
            export const jsxs = jsx;
          ` : args.path === "react-dom" ? `export const createPortal = child => child;`
            : args.path.endsWith("ClipListItemPreviewRow") ? `export const ClipListItemPreviewRow = props => ({ type: "preview", props });`
            : `export const CopyToastClipActions = props => ({ type: "actions", props });`,
          loader: "js"
        }));
        if (baseline || passiveBaseline) builder.onLoad({ filter: /[\\/]ToastHost\.tsx$/ }, async args => {
          let source = await readFile(args.path, "utf8");
          if (baseline) {
            assert.match(source, /reason === "timeout" && \(hoveredToastIdsRef\.current\.has\(id\) \|\| menuToastIdsRef\.current\.has\(id\)\)/);
            // Retain the menu lease; restore only the old guard on explicit dismissal.
            source = source.replace('reason === "timeout" && (hoveredToastIdsRef.current.has(id) || menuToastIdsRef.current.has(id))', '(hoveredToastIdsRef.current.has(id) || menuToastIdsRef.current.has(id))');
          }
          if (passiveBaseline) {
            assert.match(source, /useLayoutEffect\(\(\) => \{\r?\n    const hasActiveOverlayToast/);
            source = source.replace(/useLayoutEffect\(\(\) => \{(\r?\n    const hasActiveOverlayToast)/, "useEffect(() => {$1");
          }
          return { contents: source, loader: "tsx" };
        });
      }
    }]
  });
  return result.outputFiles[0].text;
}

const compiled = await compile();
function fixture(source = compiled, { overlay = true } = {}) {
  const instances = new Map(), effects = [], requests = [], nativeMessages = [];
  const timers = new Map(), timerHistory = new Map(), events = new Map(), storage = new Map();
  const attributes = new Map(), classes = new Set(overlay ? ["cliphost-copy-toast-overlay"] : []);
  let now = 0, sequence = 0, current, cursor, dirty = true, tree, api, viewports = new Map();
  const sameDeps = (a, b) => a && b && a.length === b.length && a.every((value, index) => Object.is(value, b[index]));
  const hooks = {
    useState(initial) {
      const index = cursor++;
      if (!(index in current)) {
        const slot = { value: typeof initial === "function" ? initial() : initial };
        slot.set = update => {
          const value = typeof update === "function" ? update(slot.value) : update;
          if (!Object.is(value, slot.value)) { slot.value = value; dirty = true; }
        };
        current[index] = slot;
      }
      return [current[index].value, current[index].set];
    },
    useRef(initial) {
      const index = cursor++;
      return current[index] ??= { current: initial };
    },
    useMemo(callback, deps) {
      const index = cursor++;
      if (!current[index] || !sameDeps(current[index].deps, deps)) current[index] = { value: callback(), deps };
      return current[index].value;
    },
    useEffect(callback, deps, phase) {
      const index = cursor++;
      if (!current[index]) current[index] = {};
      const slot = current[index];
      if (!sameDeps(slot.deps, deps)) { slot.deps = deps; effects.push({ slot, callback, phase }); }
    }
  };
  class HTMLElement {}
  const classList = {
    add: name => classes.add(name), contains: name => classes.has(name),
    toggle(name, force) { if (force ?? !classes.has(name)) classes.add(name); else classes.delete(name); }
  };
  const overlayRoot = Object.assign(new HTMLElement(), { classList });
  const document = {
    documentElement: { classList, getAttribute: key => attributes.get(key), setAttribute: (key, value) => attributes.set(key, value) },
    querySelector: selector => selector === ".copy-toast-overlay-root" && overlay ? overlayRoot : null,
    body: new HTMLElement()
  };
  const window = {
    location: { hostname: "127.0.0.1", port: "5280", origin: "http://127.0.0.1:5280", href: "http://127.0.0.1:5280/overlay/copy-toast", pathname: "/overlay/copy-toast", search: "", hash: "" },
    __INTELLITOOLS_HOST_BOOT__: { hostKind: "tauri", apiPort: 28965, sourceWindowLabel: "copy-toast" },
    chrome: { webview: { postMessage: payload => nativeMessages.push(payload) } },
    innerWidth: 420, innerHeight: 500, devicePixelRatio: 1.25,
    addEventListener: (name, callback) => events.set(name, callback),
    removeEventListener: (name, callback) => { if (events.get(name) === callback) events.delete(name); },
    requestAnimationFrame: () => 0, cancelAnimationFrame() {},
    setTimeout(callback, delay) {
      const id = ++sequence, timer = { callback, due: now + delay, delay };
      timers.set(id, timer); timerHistory.set(id, timer); return id;
    },
    clearTimeout: id => timers.delete(id)
  };
  const context = vm.createContext({
    __hooks: hooks, window, document, HTMLElement, location: window.location,
    URL, URLSearchParams, Event, console,
    Date: class extends Date { static now() { return now; } },
    sessionStorage: { getItem: key => storage.get(key) ?? null, setItem: (key, value) => storage.set(key, value) },
    fetch: async (url, options) => {
      requests.push({ url, payload: JSON.parse(options.body) });
      return { ok: true, headers: { get: () => "application/json" }, json: async () => undefined };
    }
  });
  vm.runInContext(source, context);
  function renderComponent(component, props, key) {
    const previous = current, previousCursor = cursor;
    current = instances.get(key) ?? [];
    instances.set(key, current); cursor = 0;
    try { return component(props); } finally { current = previous; cursor = previousCursor; }
  }
  function expand(node, key) {
    if (Array.isArray(node)) return node.map((child, index) => expand(child, `${key}/${index}`));
    if (!node || typeof node !== "object") return node;
    if (typeof node.type === "function") {
      const childKey = node.props.toastId ? `card:${node.props.toastId}` : `${key}:${node.type.name}`;
      return expand(renderComponent(node.type, node.props, childKey), childKey);
    }
    return { ...node, props: { ...node.props, children: expand(node.props.children, `${key}/children`) } };
  }
  function flushEffects(phase) {
    const ready = effects.filter(effect => effect.phase === phase);
    for (let index = effects.length - 1; index >= 0; index--) if (effects[index].phase === phase) effects.splice(index, 1);
    for (const { slot, callback } of ready) { slot.cleanup?.(); slot.cleanup = callback(); }
  }
  function renderCommit() {
    dirty = false;
    tree = renderComponent(context.toastModule.ToastProvider, { children: null }, "provider");
    api = tree.props.value;
    viewports = new Map();
    for (const child of tree.props.children.filter(child => child?.type?.name === "ToastViewport")) {
      viewports.set(child.props.placement, expand(renderComponent(child.type, child.props, `viewport:${child.props.placement}`), `viewport:${child.props.placement}`));
    }
    flushEffects("layout");
  }
  function settle() {
    for (let attempts = 0; dirty || effects.length; attempts++) {
      assert.ok(attempts < 30, "fixture render effects must settle");
      // React can flush an older commit's passive effects after a click queues
      // state but before committing its synchronous render. Model that order.
      if (dirty) { flushEffects("passive"); renderCommit(); }
      flushEffects("layout"); flushEffects("passive");
    }
  }
  const find = (node, predicate) => {
    if (Array.isArray(node)) { for (const child of node) { const match = find(child, predicate); if (match) return match; } return null; }
    if (!node || typeof node !== "object") return null;
    return predicate(node) ? node : find(node.props?.children, predicate);
  };
  const records = () => Array.from(tree.props.children).filter(child => child?.type?.name === "ToastViewport").flatMap(child => Array.from(child.props.toasts));
  const article = id => {
    for (const viewport of viewports.values()) { const card = find(viewport, node => node.props?.["data-toast-id"] === id); if (card) return card; }
    throw new Error(`Missing rendered toast ${id}`);
  };
  settle();
  return {
    requests, nativeMessages, timers, timerHistory,
    get api() { return api; },
    records, settle,
    show(input, commit = true) { const id = api.showToast(input); if (commit) settle(); return id; },
    hover(placement, id) { viewports.get(placement).props.onPointerEnter(); article(id).props.onPointerEnter(); settle(); },
    leave(placement) { viewports.get(placement)?.props.onPointerLeave(); settle(); },
    close(id, commit = true) {
      const card = article(id);
      card.props.onFocus?.();
      find(card, node => node.type === "button" && node.props.className === "cliphost-toast__dismiss").props.onClick();
      if (commit) settle();
    },
    consume(id) { find(article(id), node => node.type === "actions").props.onConsumed(); settle(); },
    exitAnimationEnd(id) {
      const card = article(id);
      card.props.onAnimationEnd({ currentTarget: card, target: card, animationName: "cliphost-toast-bottom-exit" });
      settle();
    },
    enterCommitWithoutPassiveEffects(id) {
      const card = article(id);
      card.props.onAnimationEnd({ currentTarget: card, target: card, animationName: "cliphost-toast-bottom-enter" });
      flushEffects("passive"); renderCommit();
      assert.ok(effects.some(effect => effect.phase === "passive"), "leave older passive effects pending");
    },
    advance(ms) {
      const end = now + ms;
      for (;;) {
        const next = [...timers].filter(([, timer]) => timer.due <= end).sort((a, b) => a[1].due - b[1].due || a[0] - b[0])[0];
        if (!next) break;
        now = next[1].due; timers.delete(next[0]); next[1].callback(); settle();
      }
      now = end;
    },
    actions: () => requests.map(request => request.payload.action).filter(action => action === "idle" || action === "dismiss")
  };
}

const clipItem = { id: "clip-test", kind: "text", displayText: "card content", title: "", summary: "" };
const checks = [];
for (const placement of ["top-right", "bottom-center", "bottom-right"]) {
  for (const withClipItem of [false, true]) {
    const f = fixture();
    const closing = f.show({ message: "close me", placement, durationMs: 0, ...(withClipItem ? { clipItem } : {}) });
    const remaining = f.show({ message: "keep me", placement, durationMs: 0 });
    f.hover(placement, closing); f.close(closing);
    assert.equal(f.records().find(toast => toast.id === closing).phase, "exiting", `${placement}/${withClipItem}: actual X callback exits while still hovered`);
    assert.notEqual(f.records().find(toast => toast.id === remaining).phase, "exiting");
    assert.deepEqual(f.actions(), [], "one card close never dismisses a nonempty overlay stack");
    f.leave(placement); f.advance(379);
    assert.ok(f.records().some(toast => toast.id === closing), "retain original 380ms exit fallback");
    f.advance(1);
    assert.deepEqual(f.records().map(toast => toast.id), [remaining], "leave cannot resurrect the explicitly closing card");
    assert.deepEqual(f.actions(), []);
  }
}
checks.push("Actual text and clip-card X callbacks exit under hover for all placements; remaining cards and 380ms fallback survive.");

{
  const f = fixture(compiled, { overlay: false });
  const closing = f.show({ message: "inline close", durationMs: 0, placement: "top-right" });
  const remaining = f.show({ message: "inline keep", durationMs: 0, placement: "top-right" });
  f.hover("top-right", closing); f.close(closing);
  assert.deepEqual(f.records().map(toast => toast.id), [remaining], "inline upper-right X removes only its hovered card immediately");
  f.leave("top-right"); f.advance(5000);
  assert.deepEqual(f.records().map(toast => toast.id), [remaining]);
  assert.deepEqual(f.actions(), [], "inline upper-right close never hides the native overlay window");
}
checks.push("Ordinary inline upper-right X removes only its hovered card and sends no overlay close/idle request.");

{
  const f = fixture();
  const id = f.show({ message: "permanent", durationMs: 0, placement: "top-right" });
  assert.equal(f.timers.size, 0, "permanent toast has no automatic timer");
  f.hover("top-right", id); f.close(id);
  assert.deepEqual(f.actions(), ["dismiss"], "last hovered permanent X sends explicit host close without pointerleave");
  assert.equal(f.records()[0].phase, "exiting");
  const fallback = [...f.timerHistory.values()].at(-1).callback;
  f.exitAnimationEnd(id); fallback(); f.settle();
  assert.deepEqual(f.records(), []);
  assert.deepEqual(f.actions(), ["dismiss"], "animation and fallback removal are idempotent");
  assert.equal(f.nativeMessages.length, 0, "Rust notification uses HTTP rather than the C# WebView transport");
  const close = f.requests.find(request => request.payload.action === "dismiss");
  assert.match(close.url, /\/api\/clip\/toast$/);
  assert.deepEqual(close.payload, { v: 1, kind: "clipToast", action: "dismiss", sourceHostWindow: "copy-toast" });
}
checks.push("Last hovered permanent card sends exactly one existing host dismiss through the real Rust HTTP bridge.");

{
  const f = fixture();
  const old = f.show({ message: "old", durationMs: 0, placement: "top-right" });
  f.hover("top-right", old); f.close(old, false);
  const replacement = f.show({ message: "replacement", durationMs: 1000, placement: "bottom-right" }, false);
  f.settle();
  assert.deepEqual(f.actions(), [], "same-commit replacement in another placement prevents a global close");
  f.advance(380);
  assert.deepEqual(f.records().map(toast => toast.id), [replacement], "old finalizer cannot remove the replacement");
  assert.deepEqual(f.actions(), []);
  f.advance(620);
  assert.equal(f.records()[0].phase, "exiting");
  assert.deepEqual(f.actions(), ["idle"], "nonempty commit clears explicit intent before later automatic expiry");
}
checks.push("A replacement across overlay placements prevents old close/exit work from hiding the new stack; its expiry stays automatic.");

{
  const f = fixture();
  const id = f.show({ message: "timed", durationMs: 1000, placement: "top-right" });
  f.advance(400); f.hover("top-right", id); f.advance(5000);
  assert.notEqual(f.records()[0].phase, "exiting", "normal automatic timeout pauses throughout hover");
  assert.deepEqual(f.actions(), []);
  f.leave("top-right"); f.advance(599);
  assert.notEqual(f.records()[0].phase, "exiting", "resume retains remaining automatic duration");
  f.advance(1);
  assert.equal(f.records()[0].phase, "exiting");
  assert.deepEqual(f.actions(), ["idle"], "automatic empty stack retains idle notification");
  f.advance(380); assert.deepEqual(f.records(), []);
}
checks.push("Automatic expiry still pauses on hover, resumes remaining time and emits idle for the empty stack.");

{
  const f = fixture();
  const id = f.show({ message: "queued timeout", durationMs: 1000, placement: "bottom-center" });
  const queued = [...f.timerHistory.values()][0].callback;
  f.hover("bottom-center", id); queued(); f.settle();
  assert.notEqual(f.records()[0].phase, "exiting", "already-queued automatic callback defers under hover");
  assert.deepEqual(f.actions(), []);
  f.close(id);
  assert.equal(f.records()[0].phase, "exiting", "explicit close clears pending automatic dismissal");
  assert.deepEqual(f.actions(), ["dismiss"]);
  f.leave("bottom-center"); f.advance(380);
  assert.deepEqual(f.records(), []);
  assert.deepEqual(f.actions(), ["dismiss"]);
}
checks.push("Queued expiry remains deferred while hovered; an explicit close clears pending/paused state and cannot revive on leave.");

{
  const f = fixture();
  const id = f.show({ clipItem, durationMs: 0, placement: "bottom-center" });
  f.hover("bottom-center", id); f.consume(id);
  assert.equal(f.records()[0].phase, "exiting", "successful card action uses explicit dismissal");
  assert.deepEqual(f.actions(), ["dismiss"]);
}
{
  const f = fixture();
  const id = f.show({ message: "context API", durationMs: 0, placement: "top-right" });
  f.hover("top-right", id); f.api.dismissToast(id); f.settle();
  assert.equal(f.records()[0].phase, "exiting", "public dismiss API defaults to explicit");
  assert.deepEqual(f.actions(), ["dismiss"]);
}
checks.push("Public dismiss and successful card-action callbacks remain explicit under hover.");

{
  const f = fixture();
  const id = f.show({ message: "late passive effects", durationMs: 0, placement: "top-right" });
  f.hover("top-right", id);
  f.enterCommitWithoutPassiveEffects(id);
  f.close(id);
  assert.equal(f.records()[0].phase, "exiting");
  assert.deepEqual(f.actions(), ["dismiss"], "old passive effects cannot erase a newer explicit close before the empty commit");
}
checks.push("The stack transition is a layout effect; delayed older passive effects cannot turn explicit last-card close into idle.");

const oldHoverGuard = await compile({ baseline: true });
{
  const f = fixture(oldHoverGuard);
  const id = f.show({ message: "baseline", durationMs: 0, placement: "top-right" });
  f.hover("top-right", id); f.close(id);
  assert.throws(() => assert.equal(f.records()[0].phase, "exiting"), assert.AssertionError,
    "restoring the old all-dismiss hover guard in memory must reproduce the reported X failure");
  assert.deepEqual(f.actions(), []);
}
checks.push("An in-memory bundle restoring the old hover guard fails the same actual X-callback assertion; source files remain untouched.");
const oldPassiveTransition = await compile({ passiveBaseline: true });
{
  const f = fixture(oldPassiveTransition);
  const id = f.show({ message: "passive baseline", durationMs: 0, placement: "top-right" });
  f.hover("top-right", id); f.enterCommitWithoutPassiveEffects(id); f.close(id);
  assert.throws(() => assert.deepEqual(f.actions(), ["dismiss"]), assert.AssertionError,
    "restoring the passive transition in memory must expose the erased explicit close intent");
  assert.deepEqual(f.actions(), ["idle"]);
}
checks.push("An in-memory passive-effect baseline reproduces the old-effect ordering defect and emits idle instead of explicit dismiss.");
console.log(JSON.stringify({ ok: true, nativeMouseInput: false, checks }, null, 2));
