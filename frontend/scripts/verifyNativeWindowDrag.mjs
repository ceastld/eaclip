// Run from frontend: node scripts/verifyNativeWindowDrag.mjs
// Exercise the actual window bridge and titlebar effects without native windows/HTTP.
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { build } from "esbuild";

const compiled = await build({
  stdin: {
    contents: `export {
      beginClipHostWindowDragMove, postClipHostWindowAction,
      queryClipHostNativeTitlebarDragSupport, isClipHostNativeTitlebarDragEnabled,
      CLIP_HOST_NATIVE_DRAG_REGIONS_CLASS
    } from "./src/core/clipHostWindowBridge";
    export { ClipHostTitleBar } from "./src/ui/ClipHostTitleBar";`,
    resolveDir: fileURLToPath(new URL("../", import.meta.url)),
    loader: "ts"
  },
  bundle: true,
  write: false,
  format: "iife",
  globalName: "windowBridge",
  jsx: "automatic",
  plugins: [{
    name: "react-hook-fixture",
    setup(builder) {
      builder.onResolve({ filter: /^(react|react\/jsx-runtime|react-router-dom)$/ }, args => ({ path: args.path, namespace: "fixture" }));
      builder.onLoad({ filter: /.*/, namespace: "fixture" }, args => ({
        contents: args.path === "react" ? `
          export const useEffect = callback => globalThis.__effects.push(callback);
          export const useLayoutEffect = () => {};
          export const useState = initial => [typeof initial === "function" ? initial() : initial, () => {}];
          export const useRef = current => ({ current });
          export const useMemo = callback => callback();
          export const useCallback = callback => callback;
          export const createContext = value => ({ value });
          export const useContext = context => globalThis.__previewDrag ? { beginDragMove: globalThis.__previewDrag } : context.value;
        ` : args.path === "react/jsx-runtime" ? `
          export const Fragment = "fragment";
          export const jsx = (type, props) => ({ type, props });
          export const jsxs = jsx;
        ` : `
          export const useLocation = () => window.location;
          export const useNavigate = () => () => {};
          export const NavLink = "a";
        `,
        loader: "js"
      }));
    }
  }],
  define: {
    "import.meta.env.DEV": "false",
    "import.meta.env.PROD": "true",
    "import.meta.env": "{}"
  }
});

const flush = () => new Promise(resolve => setImmediate(resolve));
const pointerdown = { clientX: 72.5, clientY: 18.25, devicePixelRatio: 1.25 };

function renderer({ hostKind, label = "clipboard", invokeResult = "success", supportResult = false, syncResult, previewDrag } = {}) {
  const calls = [], http = [], native = [], warnings = [], order = [];
  const storage = new Map(), attributes = new Map(), classes = new Set();
  let syncAccesses = 0, syncStarts = 0;
  const window = {
    location: {
      hostname: "127.0.0.1", port: "5280", origin: "http://127.0.0.1:5280",
      href: "http://127.0.0.1:5280/clipboard", pathname: "/clipboard", search: "", hash: ""
    },
    addEventListener() {},
    removeEventListener() {},
    dispatchEvent() {},
    devicePixelRatio: 1.25,
    __clipHostWindowState: { host: label }
  };
  if (hostKind) {
    window.__INTELLITOOLS_HOST_BOOT__ = {
      hostKind, apiPort: hostKind === "tauri" ? 28965 : 28865,
      sourceWindowLabel: label
    };
    const webview = {
      postMessage(payload) {
        order.push("notify");
        native.push(JSON.parse(payload));
      }
    };
    Object.defineProperty(webview, "hostObjects", {
      get() {
        syncAccesses++;
        if (hostKind === "tauri") throw new Error("Tauri must never read the C# COM host");
        return { sync: { clipHostWindow: syncResult ? {
          beginCaptionDrag() {
            order.push("sync");
            syncStarts++;
            if (syncResult === "throw") throw new Error("sync host unavailable");
          }
        } : undefined } };
      }
    });
    window.chrome = { webview };
  }
  if (hostKind === "tauri" && invokeResult !== "missing") {
    window.__TAURI_INTERNALS__ = {
      invoke(...args) {
        calls.push(args);
        if (args[0] === "get_native_titlebar_drag_support") {
          if (supportResult === "throw") throw new Error("native capability query failed");
          if (supportResult === "reject") return Promise.reject(new Error("native capability query failed"));
          return typeof supportResult === "function" ? supportResult() : Promise.resolve(supportResult);
        }
        if (invokeResult === "throw") throw new Error("native dispatch failed");
        if (invokeResult === "reject") return Promise.reject(new Error("native dispatch failed"));
        return Promise.resolve();
      }
    };
  }
  const document = {
    documentElement: {
      classList: { add: name => classes.add(name), remove: name => classes.delete(name), contains: name => classes.has(name) },
      setAttribute: (key, value) => attributes.set(key, value),
      getAttribute: key => attributes.get(key),
      style: { setProperty() {} }
    }
  };
  const context = vm.createContext({
    window, document, location: window.location, URL, URLSearchParams, Event,
    Element: class Element {},
    CustomEvent: class CustomEvent extends Event {
      constructor(type, { detail } = {}) { super(type); this.detail = detail; }
    },
    __effects: [], __previewDrag: previewDrag,
    console: { warn: (...args) => warnings.push(args) },
    sessionStorage: {
      getItem: key => storage.get(key) ?? null,
      setItem: (key, value) => storage.set(key, value)
    },
    fetch: async (url, options) => {
      http.push({ url, body: JSON.parse(options.body) });
      return { ok: true, headers: { get: () => "application/json" }, json: async () => undefined };
    }
  });
  vm.runInContext(compiled.outputFiles[0].text, context);
  return {
    start: (anchor = pointerdown) => context.windowBridge.beginClipHostWindowDragMove(anchor),
    startWithoutAnchor: () => context.windowBridge.beginClipHostWindowDragMove(),
    querySupport: () => context.windowBridge.queryClipHostNativeTitlebarDragSupport(),
    isNativeEnabled: () => context.windowBridge.isClipHostNativeTitlebarDragEnabled(),
    postMove: () => context.windowBridge.postClipHostWindowAction("beginWindowMove", false),
    setNativeClass: () => classes.add(context.windowBridge.CLIP_HOST_NATIVE_DRAG_REGIONS_CLASS),
    // Minimal Element whose closest() matches selector parts by leading class name.
    makeTarget(className) {
      const target = new context.Element();
      target.closest = selector => selector.split(",").some(part => {
        const name = part.trim().slice(1).split(/[:\s>]/)[0];
        return name === className;
      }) ? target : null;
      return target;
    },
    mountTitlebar() {
      context.__effects = [];
      const tree = context.windowBridge.ClipHostTitleBar();
      const cleanups = context.__effects.map(callback => callback()).filter(callback => typeof callback === "function");
      return { tree, unmount: () => cleanups.forEach(callback => callback()) };
    },
    window, document, calls, http, native, warnings, order,
    get syncAccesses() { return syncAccesses; },
    get syncStarts() { return syncStarts; }
  };
}

for (const label of ["clipboard", "main", "panel"]) {
  const view = renderer({ hostKind: "tauri", label });
  // A stale shared SPA route/cache must not let the page retarget native IPC.
  view.window.__clipHostWindowState.host = label === "clipboard" ? "main" : "clipboard";
  view.start();
  await flush();
  assert.deepEqual(JSON.parse(JSON.stringify(view.calls)), [["begin_host_window_drag", pointerdown]], `${label}: one anchored command with native sender identity`);
  assert.equal(view.http.length, 0, `${label}: no parallel HTTP drag notification`);
  assert.equal(view.native.length, 0, `${label}: no C# notification`);
  assert.equal(view.syncAccesses, 0, `${label}: no C# COM lookup`);
  assert.equal(view.warnings.length, 0);
}

// Native execution may happen after a fast move or DPI/global state change.
// Preserve the captured CSS point and DPR; conversion belongs to the owner HWND.
const fast = renderer({ hostKind: "tauri" });
const anchor = { ...pointerdown };
fast.start(anchor);
anchor.clientX = 350;
anchor.clientY = 260;
anchor.devicePixelRatio = 2;
fast.window.devicePixelRatio = 2;
await flush();
assert.deepEqual(JSON.parse(JSON.stringify(fast.calls[0][1])), pointerdown, "late changes cannot retarget the original grab anchor");
assert.equal(fast.http.length, 0);

// Invalid local coordinates are rejected by native bounds validation. A rejection
// must not trigger the old HTTP path, which would sample a newer cursor position.
const outside = renderer({ hostKind: "tauri", invokeResult: "reject" });
const invalidAnchor = { clientX: -0.5, clientY: 18.25, devicePixelRatio: 1.25 };
outside.start(invalidAnchor);
await flush();
assert.deepEqual(JSON.parse(JSON.stringify(outside.calls[0][1])), invalidAnchor);
assert.equal(outside.http.length, 0);
assert.equal(outside.syncAccesses, 0);
assert.equal(outside.warnings.length, 1);

const noAnchor = renderer({ hostKind: "tauri" });
noAnchor.startWithoutAnchor();
await flush();
assert.equal(noAnchor.calls.length, 0, "a Tauri drag cannot start from a later cursor sample");
assert.equal(noAnchor.http.length, 0);
assert.equal(noAnchor.syncAccesses, 0);
assert.equal(noAnchor.warnings.length, 1);

for (const invokeResult of ["reject", "throw", "missing"]) {
  const view = renderer({ hostKind: "tauri", invokeResult });
  view.start();
  await flush();
  assert.equal(view.calls.length, invokeResult === "missing" ? 0 : 1);
  assert.equal(view.http.length, 0, `${invokeResult}: a drag must not be replayed over HTTP`);
  assert.equal(view.native.length, 0);
  assert.equal(view.syncAccesses, 0);
  assert.equal(view.warnings.length, 1, `${invokeResult}: dispatch failure is recorded`);
}

const csharp = renderer({ hostKind: "csharp", syncResult: "success", label: "panel" });
csharp.startWithoutAnchor();
await flush();
assert.equal(csharp.syncStarts, 1);
assert.deepEqual(csharp.order, ["sync", "notify"], "C# still starts synchronously before notifying");
assert.deepEqual(csharp.native, [{ v: 1, kind: "clipHostWindow", action: "beginWindowMove", host: "panel", value: true }]);
assert.equal(csharp.http.length, 0);

for (const syncResult of [undefined, "throw"]) {
  const view = renderer({ hostKind: "csharp", syncResult });
  view.start();
  await flush();
  assert.equal(view.native.length, 1, "unavailable C# sync host retains one fallback notification");
  assert.equal(view.native[0].value, false);
  assert.equal(view.http.length, 0);
}

const browser = renderer();
browser.startWithoutAnchor();
await flush();
assert.equal(browser.http.length, 1, "browser preview retains HTTP fallback");
assert.match(browser.http[0].url, /\/api\/clip\/host-window$/);
assert.deepEqual(browser.http[0].body, { v: 1, kind: "clipHostWindow", action: "beginWindowMove", host: "clipboard", value: false });
assert.equal(browser.native.length, 0);

for (const label of ["clipboard", "main", "panel"]) {
  const view = renderer({ hostKind: "tauri", label, supportResult: true });
  const first = view.querySupport();
  const second = view.querySupport();
  assert.equal(first, second, `${label}: capability query shares one request`);
  assert.equal(await first, true);
  assert.equal(view.isNativeEnabled(), false, "capability alone does not disable IPC before CSS is mounted");
  const mounted = view.mountTitlebar();
  await flush();
  assert.equal(view.isNativeEnabled(), true, `${label}: actual titlebar effect enables native CSS`);
  mounted.tree.props.onPointerDown({ button: 0, target: null, ...pointerdown, pointerId: 1 });
  view.start();
  view.startWithoutAnchor();
  view.postMove();
  await flush();
  assert.deepEqual(JSON.parse(JSON.stringify(view.calls)), [["get_native_titlebar_drag_support"]], `${label}: native region never starts a second drag over IPC`);
  assert.equal(view.http.length, 0);
  assert.equal(view.native.length, 0);
  assert.equal(view.syncAccesses, 0);
  assert.equal(view.warnings.length, 0);
  // Native slots never reach the page, but a press that does must not start twice.
  for (const slot of ["clip-host-titlebar-title", "clip-host-titlebar-context-label", "clip-host-titlebar-drag"]) {
    mounted.tree.props.onPointerDown({ button: 0, target: view.makeTarget(slot), ...pointerdown, pointerId: 1 });
  }
  // Controls keep their own clicks.
  mounted.tree.props.onPointerDown({ button: 0, target: view.makeTarget("clip-host-titlebar-btn"), ...pointerdown, pointerId: 1 });
  await flush();
  assert.equal(view.calls.length, 1, `${label}: native slots and controls never start an IPC drag`);
  // Gaps outside native slots (grid gap, padding, beside the settings search) still drag.
  mounted.tree.props.onPointerDown({ button: 0, target: view.makeTarget("clip-host-titlebar-left"), ...pointerdown, pointerId: 1 });
  await flush();
  assert.deepEqual(JSON.parse(JSON.stringify(view.calls)),
    [["get_native_titlebar_drag_support"], ["begin_host_window_drag", pointerdown]],
    `${label}: a titlebar gap outside native slots falls back to one anchored invoke`);
  mounted.unmount();
  assert.equal(view.isNativeEnabled(), false, "unmount removes only the native class it owns");
}

for (const supportResult of [false, "true", "reject", "throw"]) {
  const view = renderer({ hostKind: "tauri", supportResult });
  const mounted = view.mountTitlebar();
  await flush();
  assert.equal(view.isNativeEnabled(), false, `${supportResult}: only literal true enables native CSS`);
  assert.equal(await view.querySupport(), false);
  mounted.tree.props.onPointerDown({ button: 0, target: null, ...pointerdown, pointerId: 1 });
  await flush();
  assert.deepEqual(JSON.parse(JSON.stringify(view.calls)), [["get_native_titlebar_drag_support"], ["begin_host_window_drag", pointerdown]]);
  assert.equal(view.http.length, 0, "unsupported native CSS retains one anchored invoke");
  assert.equal(view.syncAccesses, 0);
  assert.equal(view.warnings.length, ["reject", "throw"].includes(supportResult) ? 1 : 0);
  mounted.unmount();
}

const missingCapability = renderer({ hostKind: "tauri", invokeResult: "missing" });
missingCapability.mountTitlebar();
await flush();
assert.equal(await missingCapability.querySupport(), false);
assert.equal(missingCapability.isNativeEnabled(), false);
assert.equal(missingCapability.http.length, 0);

// A late answer must not set native CSS on an unmounted titlebar or a different host.
for (const change of ["unmount", "windowLabel", "document"]) {
  let resolveSupport;
  const answer = new Promise(resolve => { resolveSupport = resolve; });
  const view = renderer({ hostKind: "tauri", supportResult: () => answer });
  const mounted = view.mountTitlebar();
  if (change === "unmount") mounted.unmount();
  if (change === "windowLabel") view.window.__INTELLITOOLS_HOST_BOOT__.sourceWindowLabel = "main";
  if (change === "document") view.document.documentElement = {
    classList: { add() { throw new Error("late query touched another document"); }, contains: () => false },
    getAttribute: () => undefined
  };
  resolveSupport(true);
  await flush();
  assert.equal(view.isNativeEnabled(), false, `${change}: late capability answer is ignored`);
}

const remount = renderer({ hostKind: "tauri", supportResult: true });
const oldMount = remount.mountTitlebar();
await flush();
const newMount = remount.mountTitlebar();
await flush();
oldMount.unmount();
assert.equal(remount.isNativeEnabled(), true, "old cleanup cannot remove a newer titlebar's native class");
newMount.unmount();
assert.equal(remount.isNativeEnabled(), false);
assert.equal(remount.calls.length, 1, "remount does not repeat the native capability query");

for (const hostKind of ["csharp", undefined]) {
  const view = renderer({ hostKind, syncResult: "success" });
  view.setNativeClass();
  assert.equal(await view.querySupport(), false, "non-Tauri hosts do not query native WebView settings");
  assert.equal(view.isNativeEnabled(), false, "native CSS state is isolated from C# and browser hosts");
  view.start();
  await flush();
  assert.equal(view.calls.length, 0);
  assert.equal(hostKind === "csharp" ? view.syncStarts : view.http.length, 1);
}

const previewMoves = [];
const preview = renderer({ hostKind: "csharp", previewDrag: (...args) => previewMoves.push(args) });
const previewMount = preview.mountTitlebar();
let prevented = false;
previewMount.tree.props.onPointerDown({ button: 0, target: null, ...pointerdown, pointerId: 9, preventDefault() { prevented = true; } });
assert.equal(prevented, true);
assert.deepEqual(previewMoves, [[72.5, 18.25, 9]], "simulated preview dragging retains its original input path");
assert.equal(preview.syncStarts, 0);
assert.equal(preview.calls.length, 0);

console.log("Native window drag bridge and titlebar capability verification passed.");
