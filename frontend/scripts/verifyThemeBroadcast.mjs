import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import ts from "typescript";
import { build } from "esbuild";

function extract(relative, predicate) {
  const source = ts.createSourceFile(relative, readFileSync(new URL(relative, import.meta.url), "utf8"),
    ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
  let found;
  function visit(node) {
    if (predicate(node, source)) found = node.getText(source);
    ts.forEachChild(node, visit);
  }
  visit(source); assert.ok(found, relative); return found;
}
const effect = extract("../src/ui/AppShell.tsx", (node, source) => ts.isExpressionStatement(node)
  && node.getText(source).startsWith("useEffect(") && node.getText(source).includes("const syncThemeFromHost"));
const appearance = extract("../src/core/apiClient.ts", node => ts.isFunctionDeclaration(node)
  && node.name?.text === "applyStoredClipAppearance").replace(/^export /, "");
const readAppearanceRevision = extract("../src/core/apiClient.ts", node => ts.isFunctionDeclaration(node)
  && node.name?.text === "readStoredClipAppearanceRevision").replace(/^export /, "");
const configMethods = ["getConfig", "updateConfig"].map(name => extract("../src/core/apiClient.ts",
  node => ts.isMethodDeclaration(node) && node.name?.getText() === name));
const savedThemeSync = extract("../src/ui/SettingsPage.tsx", node => ts.isFunctionDeclaration(node)
  && node.name?.text === "syncUiThemeFromClipConfigAfterSettingsSave");
const compiled = await build({ stdin: { contents: [
  'export * from "./src/core/uiThemeMode";',
  'export * from "./src/core/clipWindowBackgroundImage";',
  'export * from "./src/core/clipThemePalette";',
  'export * from "./src/bridge/hostEvents";'
].join("\n"), resolveDir: fileURLToPath(new URL("../", import.meta.url)), loader: "ts" },
  bundle: true, write: false, format: "iife", globalName: "themeSource",
  define: { "import.meta.env.DEV": "false", "import.meta.env.PROD": "true", "import.meta.env": "{}" } });
const compile = source => ts.transpileModule(source,
  { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;

function renderer(initial, delayImages = false) {
  const attributes = new Map(), style = new Map(), classes = new Set(), state = [];
  const imageProbes = [];
  const root = { getAttribute: key => attributes.get(key) ?? null,
    setAttribute: (key, value) => attributes.set(key, value), hasAttribute: key => attributes.has(key),
    removeAttribute: key => attributes.delete(key),
    style: { getPropertyValue: key => style.get(key) ?? "", setProperty: (key, value) => style.set(key, value),
      removeProperty: key => style.delete(key) },
    classList: { add: key => classes.add(key), remove: key => classes.delete(key), contains: key => classes.has(key),
      toggle: (key, value) => value ? classes.add(key) : classes.delete(key) } };
  let resolve, cleanup;
  const pending = new Promise(done => { resolve = done; });
  const context = vm.createContext({ document: { documentElement: root },
    window: { location: { hostname: "127.0.0.1", port: "28965", origin: "http://127.0.0.1:28965" } },
    sessionStorage: { getItem: () => null }, URL, URLSearchParams,
    Image: class {
      set src(value) { this.url = value; imageProbes.push(this); if (!delayImages) this.onload(); }
    },
    useEffect: callback => { cleanup = callback(); },
    setThemeMode: mode => state.push(mode),
    clipApi: { getConfig: options => { assert.equal(options.syncAppearance, false); return pending; } },
    setInterval: () => { throw new Error("a successful initial read must not install polling"); }, clearInterval() {}
  });
  vm.runInContext(compiled.outputFiles[0].text, context);
  Object.assign(context, context.themeSource);
  context.onBridgeEvent = context.themeSource.onHostEvent;
  vm.runInContext(compile("let storedClipAppearanceRevision = 0;\n" + readAppearanceRevision + "\n" + appearance), context);
  if (initial) context.applyStoredClipAppearance(initial);
  vm.runInContext(compile(effect), context);
  return { context, root, state, style, imageProbes, resolve, cleanup: () => cleanup(), push: config => {
    context.themeSource.deliverHostPushEnvelope({ type: "event", eventName: "clipConfigChanged", data: config });
  } };
}
const a = renderer(), b = renderer();
const next = { uiThemeMode: "custom", windowBackground: "#FF204060", fontForeground: "#FFE0E8F0",
  windowBackgroundImage: "C:/fixture/background.png", windowBackgroundBlend: 72, windowBackgroundFrostedGlass: false };
for (const view of [a, b]) {
  view.push(next);
  assert.equal(view.root.getAttribute("data-theme"), "custom");
  assert.equal(view.style.get("--bg-page"), "rgb(41 72 102 / 1)");
  assert.ok(view.style.get(view.context.WINDOW_BACKGROUND_IMAGE_CSS_VAR)?.includes("background.png"));
  assert.equal(view.style.get("--window-background-image-opacity"), String(0.15 + 0.85 * 0.72));
  view.resolve({ uiThemeMode: "light", windowBackgroundImage: "" });
}
await new Promise(done => setImmediate(done));
for (const view of [a, b]) {
  assert.equal(view.root.getAttribute("data-theme"), "custom", "late startup reads must not overwrite a pushed theme");
  assert.deepEqual(view.state, ["custom"]);
}
a.cleanup();
a.push({ uiThemeMode: "dark" });
assert.equal(a.root.getAttribute("data-theme"), "custom", "unmounted shell must unsubscribe");
b.push({ uiThemeMode: "dark", windowBackgroundImage: "", windowBackgroundBlend: 40 });
assert.equal(b.root.getAttribute("data-theme"), "dark");
assert.equal(b.style.has("--bg-page"), false, "preset mode clears custom colors");
assert.equal(b.style.has(b.context.WINDOW_BACKGROUND_IMAGE_CSS_VAR), false, "cleared image applies in other windows");
b.cleanup();
const c = renderer({ uiThemeMode: "dark", windowBackgroundImage: "C:/fixture/old.png" });
const revision = c.context.readThemeDomRevision();
c.push({ uiThemeMode: "dark", windowBackgroundImage: "C:/fixture/new.png" });
assert.equal(c.context.readThemeDomRevision(), revision, "image-only push leaves the palette revision unchanged");
c.resolve({ uiThemeMode: "dark", windowBackgroundImage: "C:/fixture/old.png" });
await new Promise(done => setImmediate(done));
assert.ok(c.style.get(c.context.WINDOW_BACKGROUND_IMAGE_CSS_VAR)?.includes("new.png"), "late startup reads must preserve image-only pushes");
c.cleanup();
const d = renderer(undefined, true);
d.push({ uiThemeMode: "dark", windowBackgroundImage: "C:/fixture/old.png" });
d.push({ uiThemeMode: "dark", windowBackgroundImage: "C:/fixture/new.png" });
d.imageProbes[1].onload();
d.imageProbes[0].onload();
assert.ok(d.style.get(d.context.WINDOW_BACKGROUND_IMAGE_CSS_VAR)?.includes("new.png"), "older image completion must not replace the new image");
d.push({ uiThemeMode: "dark", windowBackgroundImage: "C:/fixture/later.png" });
d.push({ uiThemeMode: "dark", windowBackgroundImage: "" });
d.imageProbes[2].onload();
assert.equal(d.style.has(d.context.WINDOW_BACKGROUND_IMAGE_CSS_VAR), false, "cleared background must not return on a late load");
d.resolve({ uiThemeMode: "light" });
await new Promise(done => setImmediate(done));
d.cleanup();
const e = renderer({ uiThemeMode: "dark", windowBackgroundImage: "C:/fixture/initial.png" });
e.resolve({ uiThemeMode: "dark", windowBackgroundImage: "C:/fixture/initial.png" });
await new Promise(done => setImmediate(done));
let reply;
e.context.callHost = () => new Promise(done => { reply = done; });
e.context.HostBridgeMethods = { ClipConfigGet: "get", ClipConfigUpdate: "update" };
vm.runInContext(compile("clipApi = {" + configMethods.join(",\n") + "};"), e.context);
const oldRead = e.context.clipApi.getConfig();
e.push({ uiThemeMode: "dark", windowBackgroundImage: "C:/fixture/read-winner.png" });
reply({ uiThemeMode: "dark", windowBackgroundImage: "C:/fixture/old-read.png" });
await oldRead;
assert.ok(e.style.get(e.context.WINDOW_BACKGROUND_IMAGE_CSS_VAR)?.includes("read-winner.png"), "ordinary late config reads must preserve image-only pushes");
const oldUpdate = e.context.clipApi.updateConfig({ uiThemeMode: "dark", windowBackgroundImage: "C:/fixture/old-update.png" });
e.push({ uiThemeMode: "dark", windowBackgroundImage: "C:/fixture/update-winner.png" });
reply({ ok: true });
await oldUpdate;
assert.ok(e.style.get(e.context.WINDOW_BACKGROUND_IMAGE_CSS_VAR)?.includes("update-winner.png"), "late update acknowledgement must not repaint a newer config push");
const notices = [];
e.context.CustomEvent = class { constructor(type, options) { this.type = type; this.detail = options.detail; } };
e.context.window.dispatchEvent = event => {
  notices.push(event);
  assert.equal(event.type, e.context.CeaClipThemeChangeEvent);
  e.context.applyUiThemeModeToDocument(event.detail.uiThemeMode, event.detail);
};
vm.runInContext(compile(savedThemeSync), e.context);
const savedSync = e.context.syncUiThemeFromClipConfigAfterSettingsSave();
reply(next);
await savedSync;
assert.equal(notices.length, 1);
assert.equal(notices[0].detail.windowBackground, next.windowBackground, "settings notification carries the actual custom palette");
assert.equal(e.style.get("--bg-page"), "rgb(41 72 102 / 1)", "compatibility notification must not reset custom colors");
const staleSavedSync = e.context.syncUiThemeFromClipConfigAfterSettingsSave();
e.push({ ...next, windowBackgroundImage: "C:/fixture/settings-winner.png" });
reply({ ...next, windowBackgroundImage: "C:/fixture/old-settings.png" });
await staleSavedSync;
assert.equal(notices.length, 1, "stale settings reads must not issue compatibility repaint");
assert.ok(e.style.get(e.context.WINDOW_BACKGROUND_IMAGE_CSS_VAR)?.includes("settings-winner.png"));
e.cleanup();
console.log(JSON.stringify({ ok: true, passed: ["config push updates each document", "stale startup paint is ignored", "custom palette and image stay together", "unmount releases subscription", "image-only push wins over startup read", "stale image loads are ignored", "ordinary config replies preserve newer appearance", "settings compatibility notification keeps complete palette"] }));
