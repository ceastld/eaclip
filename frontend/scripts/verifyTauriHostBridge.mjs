// Run with: node scripts/verifyTauriHostBridge.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { build } from "esbuild";

const boot = readFileSync(new URL("../../host/src-tauri/src/boot.js", import.meta.url), "utf8")
  .replaceAll("__CLIPHOST_BOOT_PORT__", "28965")
  .replaceAll("__CLIPHOST_BOOT_ROUTE__", JSON.stringify("/clipboard"));
const compiled = await build({
  stdin: {
    contents: [
      'export * from "./src/core/clipHostEnvironment";',
      'export * from "./src/core/hostWebViewMessage";',
      'export * from "./src/core/localBackendEndpoint";',
      'export * from "./src/bridge/hostClient";',
      'export * from "./src/bridge/transports";',
      'export * from "./src/core/clipboardHostOleDrag";'
    ].join("\n"),
    resolveDir: fileURLToPath(new URL("../", import.meta.url)),
    loader: "ts"
  },
  bundle: true, write: false, format: "iife", globalName: "bridge",
  define: { "import.meta.env.DEV": "true", "import.meta.env.PROD": "false",
    "import.meta.env": "{}" }
});

function renderer({ pinnedFlag = false, tauri = false, windowLabel = "clipboard" } = {}) {
  const http = [], native = [], timers = [], events = [];
  const storage = new Map(), attributes = new Map(), classes = new Set();
  const chrome = { webview: {
    postMessage(payload) { native.push(payload); },
    addEventListener() {}
  } };
  const window = {
    chrome, location: { hostname: "127.0.0.1", port: "5280", origin: "http://127.0.0.1:5280",
      href: "http://127.0.0.1:5280/clipboard", pathname: "/clipboard", search: "", hash: "" },
    addEventListener() {}, dispatchEvent() {},
    setTimeout(fn, delay) { timers.push({ fn, delay }); return timers.length; },
    clearTimeout() {}, setInterval() {}
  };
  const context = vm.createContext({
    window, location: window.location, URL, URLSearchParams, Blob, AbortSignal, DOMException,
    console, Event, crypto: { randomUUID: () => "test-id" },
    document: {
      documentElement: null,
      addEventListener(name, fn) { events.push({ name, fn }); }
    },
    sessionStorage: { getItem: (key) => storage.get(key) ?? null,
      setItem: (key, value) => storage.set(key, value) },
    fetch: async (url, init) => {
      http.push({ url, body: JSON.parse(init.body) });
      return { ok: true, headers: { get: () => "application/json" },
        json: async () => ({ ok: true, result: {} }),
        text: async () => JSON.stringify({ ok: true, result: {} }) };
    },
    EventSource: class { constructor() { throw new Error("Native WebViews must not open SSE"); } }
  });
  const nativePost = chrome.webview.postMessage;
  if (tauri) vm.runInContext(boot.replaceAll("__CLIPHOST_BOOT_WINDOW_LABEL__", JSON.stringify(windowLabel)), context);
  if (pinnedFlag) Object.defineProperty(window, "__CLIPHOST_FORCE_HTTP_RPC__", { value: true, writable: false });
  context.document.documentElement = {
    classList: { add: (name) => classes.add(name), contains: (name) => classes.has(name) },
    setAttribute: (key, value) => attributes.set(key, value),
    getAttribute: (key) => attributes.get(key)
  };
  for (const { name, fn } of events) if (name === "DOMContentLoaded") fn();
  vm.runInContext(compiled.outputFiles[0].text, context);
  return { context, window, http, native, timers, events, nativePost, bridge: context.bridge };
}

// Execute the real overlay mount effect. React rendering and preview controls
// are irrelevant here; host detection and the idle message use their real code.
const coldToastCompiled = await build({
  stdin: {
    contents: [
      'export { CopyToastOverlayPage } from "./src/ui/CopyToastOverlayPage";',
      'export { postCopyToastOverlayIdle } from "./src/core/clipHostToast";'
    ].join("\n"),
    resolveDir: fileURLToPath(new URL("../", import.meta.url)), loader: "tsx"
  },
  bundle: true, write: false, format: "iife", globalName: "coldToast",
  define: { "import.meta.env.DEV": "true", "import.meta.env.PROD": "false", "import.meta.env": "{}" },
  plugins: [{ name: "overlay-mount-fixture", setup(bundle) {
    bundle.onResolve({ filter: /^react(?:\/jsx-runtime)?$/ }, ({ path }) => ({ path, namespace: "overlay-mount" }));
    bundle.onResolve({ filter: /CopyToastDevPreviewControls$/ }, () => ({ path: "preview", namespace: "overlay-mount" }));
    bundle.onLoad({ filter: /.*/, namespace: "overlay-mount" }, ({ path }) => ({
      contents: path === "react"
        ? "export function useEffect(callback) { globalThis.__coldToastEffects.push(callback); }"
        : path === "react/jsx-runtime"
          ? "export function jsx() { return null; } export const jsxs = jsx;"
          : "export function CopyToastDevPreviewControls() { return null; }", loader: "js"
    }));
  } }]
});
for (const tauri of [true, false]) {
  const view = renderer({ tauri, windowLabel: "copy-toast" });
  view.context.__coldToastEffects = [];
  vm.runInContext(coldToastCompiled.outputFiles[0].text, view.context);
  view.context.coldToast.CopyToastOverlayPage();
  assert.equal(view.context.__coldToastEffects.length, 1);
  view.context.__coldToastEffects[0]();
  assert.equal(view.http.length, 0, "cold Rust mount must not cancel its pending toast");
  assert.equal(view.native.length, tauri ? 0 : 1, "C# warm-up still reports an empty overlay");
  if (!tauri) assert.equal(JSON.parse(view.native[0]).action, "idle");
  // A genuinely emptied toast stack must still be able to hide the Rust HWND.
  view.context.coldToast.postCopyToastOverlayIdle();
  if (tauri) {
    assert.equal(view.http.length, 1);
    assert.equal(view.http[0].body.action, "idle");
    assert.equal(view.http[0].body.sourceHostWindow, "copy-toast");
  } else {
    assert.equal(view.native.length, 2);
  }
}
console.log("Cold Tauri toast mount and C# warm-up checks passed");

// Run AppShell's actual registration effect with the document-start script.
// This isolates navigation from rendering while keeping both sides unchanged.
const appShellSource = readFileSync(new URL("../src/ui/AppShell.tsx", import.meta.url), "utf8");
const navigationBody = appShellSource.indexOf("    const go = (route: unknown): void => {");
const navigationStart = appShellSource.lastIndexOf("  useEffect(() => {", navigationBody);
const navigationEnd = appShellSource.indexOf("  }, [navigate]);", navigationBody);
assert.ok(navigationBody >= 0 && navigationStart >= 0 && navigationEnd > navigationBody);
const navigationCompiled = await build({
  stdin: {
    contents: `export function register(navigate) {\n${appShellSource.slice(navigationStart, navigationEnd + "  }, [navigate]);".length)}\n}`,
    loader: "ts"
  }, write: false, format: "iife", globalName: "frontendNavigation"
});
function registerFrontendNavigation(view, onNavigate) {
  view.context.useEffect = (callback) => callback();
  vm.runInContext(navigationCompiled.outputFiles[0].text, view.context);
  view.context.frontendNavigation.register(onNavigate);
}
const coldMain = renderer({ tauri: true, windowLabel: "main" });
const mainRoutes = [];
coldMain.window.location.assign = () => assert.fail("cold navigation must not reload the document");
coldMain.window.__clipHostAssignRoute("/main/settings/global?source=tray#section");
coldMain.window.__clipHostAssignRoute("/main/docs?source=latest#help");
for (const invalid of [null, "https://example.test/main", "//example.test/main", "/\\example.test/main"]) {
  coldMain.window.__clipHostAssignRoute(invalid);
}
coldMain.window.__clipHostDrainRoute();
registerFrontendNavigation(coldMain, (route) => mainRoutes.push(route));
assert.deepEqual(mainRoutes, ["/main/docs?source=latest#help"], "registration drains only the latest valid route");
coldMain.window.__clipHostDrainRoute();
assert.equal(mainRoutes.length, 1, "the queued route is consumed once");
coldMain.window.__clipHostAssignRoute("/main/settings/clip");
assert.deepEqual(mainRoutes, ["/main/docs?source=latest#help", "/main/settings/clip"], "ready navigation stays immediate");
for (const invalid of [null, "//example.test/main", "/\\example.test/main"]) {
  coldMain.window.__clipHostAssignRoute(invalid);
}
assert.equal(mainRoutes.length, 2, "invalid routes must not reach a registered router");
const coldPanel = renderer({ tauri: true, windowLabel: "panel" });
const panelRoutes = [];
coldPanel.window.location.assign = () => assert.fail("panel navigation must not reload the document");
coldPanel.window.__clipHostAssignRoute("/panel?favorId=panel-only&embed=1");
registerFrontendNavigation(coldPanel, (route) => panelRoutes.push(route));
assert.deepEqual(panelRoutes, ["/panel?favorId=panel-only&embed=1"]);
assert.equal(mainRoutes.length, 2, "documents do not share pending navigation");
const csharpNavigation = renderer();
const csharpRoutes = [];
registerFrontendNavigation(csharpNavigation, (route) => csharpRoutes.push(route));
csharpNavigation.window.__clipHostNavigate("/main/settings");
assert.deepEqual(csharpRoutes, ["/main/settings"], "C# navigation remains valid without a Rust drain hook");
console.log("Cold Tauri router registration and pending navigation checks passed");

// Real document-start has no documentElement yet. Boot must preserve WRY's IPC
// and tolerate the read-only marker set by previously installed native hosts.
const rust = renderer({ tauri: true, pinnedFlag: true });
assert.equal(rust.bridge.isTauriClipHost(), true);
assert.equal(rust.bridge.isTauriClipHost(), true);
assert.equal(rust.window.chrome.webview.postMessage, rust.nativePost);
assert.equal(rust.window.__INTELLITOOLS_HOST_BOOT__.initialSpaRoute, "/clipboard");
rust.bridge.initHostBridge();
await rust.bridge.callHost("clip.items.pin.toggle", { id: "rust-item" });
assert.equal(rust.native.length, 0);
assert.equal(rust.http.filter((r) => r.body.method === "clip.items.pin.toggle").length, 1);
assert.ok(rust.http.every((r) => r.url.startsWith("/__tauri-cliphost/")));
await rust.bridge.postHostWebViewMessage({ v: 1, kind: "clipHostWindow", action: "setPinned", value: true });
assert.equal(rust.http.at(-1).url, "/__tauri-cliphost/api/clip/host-window");

// Window identity survives shared routes (settings can appear in any host).
for (const windowLabel of ["clipboard", "panel", "main"]) {
  const view = renderer({tauri: true, windowLabel});
  const payload = {v:1, kind:"clipboardHostChrome", route:"/settings/clip",
    isClipboardEditing:false, requestHostKeyboardFocus:true};
  await view.bridge.postHostWebViewMessage(payload);
  assert.equal(view.http.at(-1).body.sourceHostWindow, windowLabel);
  assert.equal("sourceHostWindow" in payload, false, "transport must not mutate caller payload");
}
const nativeFocusView = renderer();
const nativeFocusPayload = {kind:"clipboardHostChrome", route:"/panel", requestHostKeyboardFocus:true};
await nativeFocusView.bridge.postHostWebViewMessage(nativeFocusPayload);
assert.deepEqual(JSON.parse(nativeFocusView.native.at(-1)), nativeFocusPayload);
console.log("Host input focus source routing checks passed");

// Deliver pushes once without a long-lived HTTP subscription per native window.
let changes = 0;
rust.bridge.onBridgeEvent("clipChanged", () => changes++);
rust.window.__clipHostDeliverInbound({ type: "event", eventName: "clipChanged", data: {} });
assert.equal(changes, 1);

// Slow C# mutations stay on C#, even when Rust is available. The old 150/200ms
// timers raced the same pin/delete/paste into the other database.
const csharp = renderer();
const pending = csharp.bridge.callHost("clip.items.pin.toggle", { id: "csharp-item" });
for (const timer of csharp.timers) if (timer.delay < 1000) await timer.fn();
assert.equal(csharp.http.length, 0);
assert.equal(csharp.native.length, 1);
csharp.window.receiveFromHost({ id: csharp.native[0].id, ok: true, result: { isTop: true } });
assert.equal((await pending).isTop, true);
assert.equal(csharp.bridge.isTauriClipHost(), false);

// A failed C# HTTP call reports failure instead of silently switching backends.
const browser = renderer();
browser.context.fetch = async (url) => { browser.http.push({ url }); throw new Error("offline"); };
await assert.rejects(new browser.bridge.HttpTransport(() => "/api/rpc").call("clip.items.delete", { id: "x" }));
assert.equal(browser.http.length, 1);
assert.equal(browser.http[0].url, "/api/rpc");
console.log("Tauri/C# bridge regression checks passed");

// Shell startup can wait for Windows to inspect a new executable. Exercise the
// real HTTP transport with a virtual clock so a delayed launch isn't reported
// as a connection failure after eight seconds (and accidentally retried).
async function pendingHttpCall({ tauri, method }) {
  const view = renderer({ tauri });
  const deadlines = [];
  let finish, requestCount = 0, outcome;
  view.context.AbortSignal = { timeout(delay) {
    const controller = new AbortController();
    deadlines.push({ delay, controller });
    return controller.signal;
  } };
  view.context.fetch = (_url, init) => {
    requestCount++;
    return new Promise((resolve, reject) => {
      finish = () => resolve({ ok:true, text:async()=>JSON.stringify({ok:true,result:{opened:true}}) });
      init.signal.addEventListener("abort", () => reject(new DOMException("deadline", "AbortError")));
    });
  };
  const call = new view.bridge.HttpTransport(() => "/api/rpc", "fixture-document").call(method, {path:"fixture.exe"});
  const observed = call.then(value => { outcome = {value}; }, error => { outcome = {error}; });
  const advance = async ms => {
    for (const timer of deadlines) if (timer.delay <= ms) timer.controller.abort();
    await new Promise(resolve => setImmediate(resolve));
  };
  return { advance, finish: () => finish(), observed, outcome: () => outcome, requests: () => requestCount };
}
for (const method of ["clip.shell.openPath", "clip.shell.openUri", "panel.item.invoke",
  "clip.items.openPath", "clip.shell.revealPath", "clip.items.reveal"]) {
  const operation = await pendingHttpCall({tauri:true, method});
  await operation.advance(45000);
  assert.equal(operation.outcome(), undefined, `${method} must remain pending during slow Windows startup`);
  assert.equal(operation.requests(), 1, "a pending open must not retry or switch transports");
  operation.finish();
  await operation.observed;
  assert.equal(operation.outcome().value.opened, true);
}
for (const parameters of [
  {tauri:true,method:"clip.items.pin.toggle"},
  {tauri:false,method:"clip.shell.openPath"}
]) {
  const operation = await pendingHttpCall(parameters);
  await operation.advance(8000);
  await operation.observed;
  assert.equal(operation.outcome().error.code, "RPC_UNAVAILABLE", "ordinary and C# calls retain their existing timeout");
  assert.equal(operation.requests(), 1);
}
const stalledOpen = await pendingHttpCall({tauri:true,method:"clip.shell.openPath"});
await stalledOpen.advance(120000);
await stalledOpen.observed;
assert.equal(stalledOpen.outcome().error.code, "RPC_UNAVAILABLE", "a stuck shell operation still has a finite deadline");
assert.equal(stalledOpen.requests(), 1);
console.log("Tauri delayed shell-open success, timeout and no-retry checks passed");

// Native OLE failures reach the existing page error callback, without retrying
// a different drag/transport. The HTTP body preserves the backend's reason.
let dragFailure;
rust.context.fetch = async () => ({ok:false, status:400, json:async()=>({error:'DoDragDrop failed: fixture'})});
assert.equal(rust.bridge.tryBeginOleDragFromClipHost(['drag-item'], (error) => { dragFailure = error.message; }), true);
for (let i=0; i<8; i++) await Promise.resolve();
assert.match(dragFailure, /DoDragDrop failed: fixture/);
assert.equal(rust.native.length, 0);
assert.equal(csharp.bridge.tryBeginOleDragFromClipHost(['drag-item']), false);
assert.equal(rust.bridge.tryBeginOleDragFromClipHost([]), false);
console.log("Tauri OLE failure reporting checks passed");

// Production embeds the SPA in tauri.localhost. Images must keep the loopback
// origin rather than being rewritten to an asset URL with a nonexistent /api.
const production = await build({
  entryPoints: [fileURLToPath(new URL("../src/core/localBackendEndpoint.ts", import.meta.url))],
  bundle: true, write: false, format: "iife", globalName: "endpoints",
  define: { "import.meta.env.DEV": "false", "import.meta.env.PROD": "true", "import.meta.env": "{}" }
});
vm.runInContext(production.outputFiles[0].text, rust.context);
assert.equal(rust.context.endpoints.getApiBase(), "http://127.0.0.1:28965/api");
assert.equal(rust.context.endpoints.rewriteLoopbackApiUrl(
  "http://127.0.0.1:28965/api/clip/items/example/image"),
  "http://127.0.0.1:28965/api/clip/items/example/image");
console.log("Bundled Tauri media URL checks passed");

// Escape first belongs to the editor/search UI. A slow host may not block the
// renderer when the key instead dismisses the native clipboard window.
const escape = readFileSync(new URL("../../host/src-tauri/src/escape.js", import.meta.url), "utf8")
  .replaceAll("__CLIPHOST_ESCAPE_TOKEN__", JSON.stringify("session-fixture"))
  .replaceAll("__CLIPHOST_ESCAPE_INPUT_TOKEN__", JSON.stringify("input-fixture"));
for (const handled of [true, false, "throws"]) {
  const calls = [];
  const context = vm.createContext({
    window: {
      __INTELLITOOLS_LOCAL_API_PORT: 29001,
      __clipHostWindowState: { host: "clipboard", escapeToken: "session-fixture" },
      __clipHostFakeFocusSearch: { handleEscape() {
        if (handled === "throws") throw new Error("renderer handler failed");
        return handled;
      } }
    },
    fetch(url, init) {
      calls.push({ url, body: JSON.parse(init.body) });
      return new Promise(() => {}); // HTTP stays pending; JS execution must finish.
    }
  });
  vm.runInContext(escape + "\nglobalThis.afterEscape = true;", context, { timeout: 1000 });
  assert.equal(context.afterEscape, true);
  assert.equal(calls.length, handled === true ? 0 : 1);
  if (calls.length) {
    assert.equal(calls[0].url, "http://127.0.0.1:29001/api/clip/host-window");
    assert.equal(calls[0].body.host, "clipboard");
    assert.equal(calls[0].body.action, "escapeUnhandled");
    assert.equal(calls[0].body.escapeToken, "session-fixture");
    assert.equal(calls[0].body.escapeInputToken, "input-fixture");
  }
}
console.log("Tauri Escape responsiveness checks passed");

for (const cached of [undefined, "later-session"]) {
  let pageCalls = 0, requestCalls = 0;
  vm.runInNewContext(escape, {
    window: {
      __clipHostWindowState: cached ? { escapeToken: cached } : undefined,
      __clipHostFakeFocusSearch: { handleEscape() { pageCalls++; return false; } }
    },
    fetch() { requestCalls++; return new Promise(() => {}); }
  }, { timeout: 1000 });
  assert.equal(pageCalls, 0, "old native Escape must not alter a new page");
  assert.equal(requestCalls, 0, "old native Escape must not ask a new display to hide");
}
console.log("Tauri native Escape display scope checks passed");

// A queued native script must not handle a layer opened since key dispatch,
// including before the asynchronous overlay notification reaches the host.
{
  let pageCalls = 0, requestCalls = 0;
  vm.runInNewContext(escape, {
    window: {
      __clipHostWindowState: { escapeToken: "session-fixture" },
      __clipHostFakeFocusSearch: {
        hasEscapeLayer: () => true,
        handleEscape() { pageCalls++; return false; }
      }
    },
    fetch() { requestCalls++; return new Promise(() => {}); }
  }, { timeout: 1000 });
  assert.equal(pageCalls, 0, "queued native Escape must leave a newer layer alone");
  assert.equal(requestCalls, 0, "queued native Escape must not hide a newer layer's parent");
}
console.log("Tauri delayed native Escape layer checks passed");

// Resize exposes surfaces below CSS. Synchronize native backgrounds after DOM
// startup and theme changes, serialize slow IPC, and avoid per-resize traffic.
const background = readFileSync(new URL("../../host/src-tauri/src/background.js", import.meta.url), "utf8");
{
  const events = new Map(), calls = [], pending = [], frames = [], cornerCalls = [];
  let frameId = 0;
  const advanceFrame = () => frames.splice(0).forEach(callback => callback());
  let observer, schemeChange, cssColor = "rgb(27, 27, 27)";
  const root = { style: {} };
  const context = vm.createContext({
    document: { readyState: "loading", documentElement: null, body: null,
      addEventListener: (name, callback) => events.set(name, callback) },
    window: {
      addEventListener: (name, callback) => events.set(name, callback),
      matchMedia: () => ({ addEventListener: (_, callback) => { schemeChange = callback; } }),
      __TAURI_INTERNALS__: { invoke(command, args) {
        if (command === "refresh_host_corners") {
          cornerCalls.push(command);
          return Promise.resolve();
        }
        assert.equal(command, "set_host_background");
        calls.push({ command, rgb: Array.from(args.rgb) });
        return new Promise((resolve) => pending.push(resolve));
      } }
    },
    MutationObserver: class { constructor(callback) { observer = callback; } observe() {} },
    requestAnimationFrame: callback => { frames.push(callback); return ++frameId; },
    getComputedStyle: (element) => {
      assert.equal(element, root, "wallpaper must use the root fallback, not transparent body");
      return { backgroundColor: cssColor, backgroundImage: "none" };
    }, console
  });
  vm.runInContext(background, context);
  assert.equal(calls.length, 0, "document-start has no DOM yet");
  context.document.documentElement = root;
  context.document.body = {};
  events.get("DOMContentLoaded")();
  assert.deepEqual(calls, [{ command: "set_host_background", rgb: [27, 27, 27] }]);
  assert.equal(cornerCalls.length, 0, "corner capture waits for the next frame");
  cssColor = "rgb(245, 247, 251)";
  observer();
  assert.equal(calls.length, 1, "a pending native update must not reorder later theme updates");
  pending.shift()();
  await new Promise((resolve) => setImmediate(resolve));
  assert.deepEqual(calls.at(-1).rgb, [245, 247, 251]);
  pending.shift()();
  await new Promise((resolve) => setImmediate(resolve));
  await observer();
  await events.get("load")();
  assert.equal(calls.length, 2, "unchanged background must not invalidate the HWND again");
  assert.equal(frames.length, 1, "startup and repeated theme mutations must coalesce corner capture");
  advanceFrame();
  assert.equal(cornerCalls.length, 1);
  assert.equal(calls.length, 2, "corner capture must not resend native background color");
  cssColor = "rgba(32, 48, 64, 0.8)";
  const customUpdate = schemeChange();
  assert.deepEqual(calls.at(-1).rgb, [32, 48, 64]);
  pending.shift()();
  await customUpdate;
  advanceFrame();
  const backgroundsBeforeResize = calls.length, cornersBeforeResize = cornerCalls.length;
  events.get("resize")();
  events.get("resize")();
  assert.equal(frames.length, 1, "resize events share one pending corner frame");
  assert.equal(cornerCalls.length, cornersBeforeResize);
  advanceFrame();
  assert.equal(cornerCalls.length, cornersBeforeResize + 1);
  assert.equal(calls.length, backgroundsBeforeResize, "dragging must not issue background-color IPC per frame");
}
console.log("Tauri native background synchronization checks passed");

// Actual boot listener: focused Escape hides once only after page handling.
for (const scenario of ["hide", "ime", "process-key", "synthetic", "repeat", "modifier", "shift-modifier",
  "page-prevented", "page-stopped", "layer-closing", "layer-opening", "layer-opening-handled",
  "hidden", "navigated", "api-handled", "missing-token", "reshown"]) {
  const view = renderer({tauri: true});
  const listener = view.events.find(event => event.name === "keydown")?.fn;
  assert.equal(typeof listener, "function", "focused Tauri WebView must route Escape");
  let layer = scenario === "layer-closing";
  let handlerCalls = 0;
  view.window.__clipHostWindowState = { host: "clipboard", escapeToken: "session-A" };
  view.window.__clipHostFakeFocusSearch = {
    hasEscapeLayer: () => layer,
    handleEscape: () => { handlerCalls++; return scenario === "api-handled" || scenario === "layer-opening-handled"; }
  };
  const event = { key: "Escape", isTrusted: true, isComposing: false, keyCode: 27,
    repeat: false, ctrlKey: false, altKey: false, metaKey: false, shiftKey: false,
    defaultPrevented: false, cancelBubble: false };
  if (scenario === "ime") event.isComposing = true;
  if (scenario === "process-key") event.keyCode = 229;
  if (scenario === "synthetic") event.isTrusted = false;
  if (scenario === "repeat") event.repeat = true;
  if (scenario === "modifier") event.ctrlKey = true;
  if (scenario === "shift-modifier") event.shiftKey = true;
  if (scenario === "missing-token") delete view.window.__clipHostWindowState.escapeToken;
  listener(event);
  // React can either dismiss the previous layer or open another during this event.
  layer = scenario.startsWith("layer-opening");
  if (scenario === "page-prevented") event.defaultPrevented = true;
  if (scenario === "page-stopped") event.cancelBubble = true;
  if (scenario === "hidden") view.context.document.visibilityState = "hidden";
  if (scenario === "navigated") delete view.window.__clipHostFakeFocusSearch;
  if (scenario === "reshown") view.window.__clipHostWindowState.escapeToken = "session-B";
  for (const timer of view.timers) if (timer.delay === 0) timer.fn();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(view.http.length, scenario === "hide" ? 1 : 0, scenario);
  if (scenario === "hide") {
    assert.equal(view.http[0].url, "/__tauri-cliphost/api/clip/host-window");
    assert.equal(view.http[0].body.action, "escapeUnhandled");
    assert.equal(view.http[0].body.escapeToken, "session-A");
  }
  if (scenario === "reshown") assert.equal(handlerCalls, 0, "late Escape must not clear new page state");
  if (scenario.startsWith("layer-opening")) assert.equal(handlerCalls, 0, "delayed Escape must not handle a newly opened layer");
}
assert.equal(renderer().events.some(event => event.name === "keydown"), false,
  "C# keyboard handling remains with its native host");
console.log("Focused Tauri Escape, page layers and IME regression checks passed");
