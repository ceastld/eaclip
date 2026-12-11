// Run the production save/edit callbacks with deliberately delayed host replies.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import ts from "typescript";

const settings = readFileSync(new URL("../src/ui/SettingsPage.tsx", import.meta.url), "utf8");
const home = readFileSync(new URL("../src/ui/MainHostHomeGlobalSettings.tsx", import.meta.url), "utf8");
const merge = readFileSync(new URL("../src/core/settingsSaveResponse.ts", import.meta.url), "utf8");
const transpile = source => ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS }
}).outputText;

function callbacks(sourceText, names) {
  const source = ts.createSourceFile("page.tsx", sourceText, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
  const pieces = [];
  const found = new Set();
  function visit(node) {
    if (ts.isVariableDeclaration(node) && names.includes(node.name.getText(source))) {
      found.add(node.name.getText(source));
      pieces.push(`globalThis.${node.getText(source)};`);
    } else if (ts.isFunctionDeclaration(node) && node.name && names.includes(node.name.text)) {
      found.add(node.name.text);
      pieces.push(node.getText(source).replace(/^export\s+/, ""));
    }
    ts.forEachChild(node, visit);
  }
  visit(source);
  assert.equal(found.size, names.length, "fixture must execute every selected production callback");
  return transpile(pieces.join("\n"));
}

function loadingEffect(sourceText) {
  const source = ts.createSourceFile("page.tsx", sourceText, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
  const pieces = [];
  function visit(node) {
    if (ts.isExpressionStatement(node) && node.getText(source).startsWith("useEffect(")
      && node.getText(source).includes("loadingRef.current = loading;")) {
      pieces.push(node.getText(source));
    }
    ts.forEachChild(node, visit);
  }
  visit(source);
  assert.equal(pieces.length, 1);
  return transpile(pieces[0]);
}

function renderer() {
  const requests = [];
  const timers = new Map();
  let timerId = 0;
  const context = vm.createContext({
    exports: {}, console, Date, structuredClone,
    useCallback: fn => fn,
    normalizeFields: fields => fields,
    buildSettingsSaveNotice: () => null,
    setSaving() {}, setError() {}, setConnected() {}, setSaveNotice() {}, setSavedAt() {}, setDirtyBump() {},
    setFields() {}, setFormsByConfigId() {},
    refreshHostElevation: async () => {}, syncUiThemeFromClipConfigAfterSettingsSave: async () => {},
    dispatchPanelContentRefresh() {}, dispatchClipFilterTabsChanged() {},
    PANEL_CONFIG_ID: "panel", AUTO_SAVE_THROTTLE_MS: 1000,
    setTimeout(fn) { const id = ++timerId; timers.set(id, fn); return id; },
    clearTimeout(id) { timers.delete(id); },
    clipApi: {
      updateConfigForm(configId, payload) {
        return new Promise(resolve => requests.push({ configId, values: structuredClone(payload.values), resolve }));
      }
    }
  });
  vm.runInContext(transpile(merge), context);
  context.mergeSettingsSaveResponse = context.exports.mergeSettingsSaveResponse;
  vm.runInContext(callbacks(settings, ["clampSettingsNumberValue", "buildConfigValues", "patchFormFieldValue"]), context);
  return {
    context, requests, timers,
    runTimer() {
      const [id, callback] = timers.entries().next().value ?? [];
      assert.ok(callback, "a continued edit must schedule a follow-up save");
      timers.delete(id);
      callback();
    }
  };
}

const field = (key, value) => ({ key, value, label: key, description: "", inputType: "text" });
const entry = (configId, fields) => ({ configId, configLabel: configId, fields });
const response = (request, overrides = {}) => ({
  configId: request.configId,
  fields: Object.entries({ ...request.values, ...overrides }).map(([key, value]) => field(key, value))
});
const values = fields => Object.fromEntries(fields.map(field => [field.key, field.value]));

// A category remains editable while its RPC waits. Navigation to/editing a
// second category must not cause either its draft or persisted baseline to vanish.
{
  const view = renderer();
  const { context: c, requests } = view;
  const initial = {
    global: entry("global", [field("Color", "initial"), field("Blend", "7")]),
    panel: entry("panel", [field("Title", "panel initial")])
  };
  c.dirtyConfigIdsRef = { current: new Set() };
  c.editRevisionsRef = { current: {} };
  c.formsByConfigIdRef = { current: structuredClone(initial) };
  c.persistedFormsSnapshotRef = { current: structuredClone(initial) };
  c.loadingRef = { current: false };
  c.savingRef = { current: false };
  const scheduled = [];
  c.scheduleThrottledAutoSave = () => {};
  c.scheduleThrottledAutoSaveRef = { current: () => scheduled.push(() => c.saveAllDirty()) };
  vm.runInContext(callbacks(settings, ["markDirty", "updateFieldValue", "applySavedForm", "saveAllDirty"]), c);

  c.updateFieldValue("global", "Color", "submitted");
  const first = c.saveAllDirty();
  assert.equal(requests.length, 1);
  c.updateFieldValue("global", "Color", "newer edit");
  c.updateFieldValue("panel", "Title", "new category edit");
  await c.saveAllDirty(); // A route-change flush must not launch an overlapping RPC.
  assert.equal(requests.length, 1);
  c.loadingRef.current = true; // A newly selected category is still loading.
  requests[0].resolve(response(requests[0], { Blend: "10" }));
  await first;
  assert.deepEqual(values(c.formsByConfigIdRef.current.global.fields), { Color: "newer edit", Blend: "10" });
  assert.deepEqual(values(c.persistedFormsSnapshotRef.current.global.fields), { Color: "submitted", Blend: "10" });
  assert.equal(values(c.persistedFormsSnapshotRef.current.panel.fields).Title, "panel initial");
  assert.ok(c.dirtyConfigIdsRef.current.has("global"));
  assert.ok(c.dirtyConfigIdsRef.current.has("panel"));
  assert.equal(c.savingRef.current, false);
  assert.ok(scheduled.length > 0);

  await scheduled.pop()(); // Its trailing timer can expire while the category loads.
  assert.equal(requests.length, 1);
  scheduled.length = 0;
  c.loading = false;
  c.useEffect = fn => fn();
  vm.runInContext(loadingEffect(settings), c);
  assert.ok(scheduled.length > 0, "category load completion must resume the unsaved draft");

  const followup = scheduled.pop()();
  assert.equal(requests[1].values.Color, "newer edit");
  assert.equal(requests[1].values.Blend, "10");
  requests[1].resolve(response(requests[1]));
  await new Promise(setImmediate);
  assert.equal(requests[2].values.Title, "new category edit");
  requests[2].resolve(response(requests[2]));
  await followup;
  assert.equal(c.dirtyConfigIdsRef.current.size, 0);
  assert.equal(values(c.persistedFormsSnapshotRef.current.panel.fields).Title, "new category edit");
}

// The home-page throttle can fire while an earlier request is pending; after
// that request completes, the remaining edit must receive a fresh timer.
{
  const view = renderer();
  const { context: c, requests } = view;
  c.configId = "homeGlobal";
  c.fieldsRef = { current: [field("LaunchAtStartup", false), field("Other", "old")] };
  c.dirtyRef = { current: false };
  c.editRevisionRef = { current: 0 };
  c.savingRef = { current: false };
  c.loadingRef = { current: false };
  c.autoSaveTimerRef = { current: null };
  c.lastAutoSaveAtRef = { current: 0 };
  c.scheduleAutoSaveRef = { current: () => c.scheduleAutoSave() };
  vm.runInContext(callbacks(home, ["saveDirty", "scheduleAutoSave", "updateFieldValue"]), c);

  c.updateFieldValue("LaunchAtStartup", true);
  const first = c.saveDirty();
  c.updateFieldValue("LaunchAtStartup", false);
  view.runTimer();
  assert.equal(requests.length, 1, "timer must not overlap the outstanding home save");
  requests[0].resolve(response(requests[0], { Other: "normalized" }));
  await first;
  assert.deepEqual(values(c.fieldsRef.current), { LaunchAtStartup: false, Other: "normalized" });
  assert.equal(c.dirtyRef.current, true);
  view.runTimer();
  assert.equal(requests[1].values.LaunchAtStartup, false);
  requests[1].resolve(response(requests[1]));
  await new Promise(setImmediate);
  assert.equal(c.dirtyRef.current, false);
  assert.equal(c.savingRef.current, false);
}
console.log("Settings delayed saves preserve newer edits, server normalization, category baselines and follow-up saves");
