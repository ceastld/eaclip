// Execute ClipboardPage's actual list loader with controlled API responses.
// No browser, native input, or application data is needed.
// Run: node scripts/verifyClipboardListFiltering.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import ts from "typescript";
import { build } from "esbuild";

const source = ts.createSourceFile("ClipboardPage.tsx",
  readFileSync(new URL("../src/ui/ClipboardPage.tsx", import.meta.url), "utf8"),
  ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
function functionSource(name) {
  const matches = [];
  function visit(node) {
    if (ts.isFunctionDeclaration(node) && node.name?.text === name) matches.push(node.getText(source));
    ts.forEachChild(node, visit);
  }
  visit(source);
  assert.equal(matches.length, 1, `Expected one production ${name}`);
  return matches[0];
}
const loader = ts.transpileModule([
  "loadList", "triggerRealtimeRefresh", "readWarmClipboardListCache", "buildAdvancedPayload", "getBaseType",
  "clipItemDtoListFingerprint"
].map(functionSource).join("\n"), { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
const changedHandlers = [];
function findChangedHandler(node) {
  if (ts.isPropertyAssignment(node) && node.name.getText(source) === "onClipChanged") {
    changedHandlers.push(node.initializer.getText(source));
  }
  ts.forEachChild(node, findChangedHandler);
}
findChangedHandler(source);
assert.equal(changedHandlers.length, 1, "Use the actual production delta invalidation callback");
const changedHandler = ts.transpileModule(`globalThis.onClipChanged = ${changedHandlers[0]};`, {
  compilerOptions: { target: ts.ScriptTarget.ES2022 }
}).outputText;
const cache = await build({
  stdin: { contents: 'export * from "./src/core/clipPrimaryTabListCache"; export * from "./src/core/clipSourceCache";',
    resolveDir: fileURLToPath(new URL("../", import.meta.url)), loader: "ts" },
  bundle: true, write: false, format: "iife", globalName: "cache"
});
const empty = { items: [], hits: [], total: 0, hasMore: false, nextSkip: 0 };
const oldItem = { id: "old", displayText: "unrelated old result" };
const defaults = { sortType: 0, usageFilter: 0, createTimeFilter: 0,
  createTimeFilterStart: "", createTimeFilterEnd: "", createTimeFilterDate: "" };

function fixture({ tauri = true, filter = { type: "all", starType: 0 }, process,
  respond = async () => empty, hydrate = async () => { throw new Error("Empty results must not hydrate old rows"); } } = {}) {
  const requests = [], state = { items: [oldItem], total: 1, hasMore: true, error: "", connected: true };
  const ref = current => ({ current });
  const context = vm.createContext({
    performance, isTauriClipHost: () => tauri, ensureClipWebSessionId() {},
    resolveRequestFilter: () => filter, pageSize: 100, wsConnected: true,
    listRequestSeqRef: ref(0), listFetchInFlightRef: ref(0), listFetchStartedAtRef: ref(0),
    loadingMoreRef: ref(false), initialLoadedRef: ref(true), itemsLengthRef: ref(1),
    refreshInFlightRef: ref(false), refreshPendingRef: ref(false), refreshStartedAtRef: ref(0),
    staleRefreshTakeoverMs: 8000, latestQueryRef: ref("old query"), latestCategoryRef: ref("all"),
    latestSeparatePinnedRef: ref(true), latestAdvancedFilterRef: ref(defaults),
    itemsSignatureRef: ref("previous-result"), latestProcessFilterPayloadRef: ref(process),
    latestActiveCustomProcessFilterIdRef: ref(process ? "custom-process" : null),
    selectedIdsForHostRef: ref([]), filterItems: [filter], activeIndex: -1, anchorIndex: -1,
    clipApi: {
      list: async (...args) => { requests.push(args); return respond(args, requests.length); },
      getClipItemsByIds: hydrate
    },
    syncListScrollGuardAfterLayout() {}
  });
  for (const key of ["items", "total", "hasMore", "loadingMore", "error", "connected", "initialLoaded"]) {
    context[`set${key[0].toUpperCase()}${key.slice(1)}`] = value => {
      state[key] = typeof value === "function" ? value(state[key]) : value;
    };
  }
  vm.runInContext(cache.outputFiles[0].text, context);
  Object.assign(context, context.cache);
  context.writeClipboardListCache({ items: [oldItem], total: 1, query: "previous query" });
  vm.runInContext(loader, context);
  vm.runInContext(changedHandler, context);
  return { context, requests, state };
}

let passed = 0;
if (!process.argv.includes("--source-race-only")) {
for (const scenario of [
  { name: "process", process: { includeExeNames: ["missing-process.exe"] } },
  { name: "date", advanced: { createTimeFilter: 1 } },
  { name: "usage", advanced: { usageFilter: 2 } },
  { name: "unpinned", filter: { type: "all", starType: 2 } },
  { name: "query", query: "no match" },
  { name: "empty library" },
  { name: "C#", tauri: false }
]) {
  const view = fixture(scenario);
  const advanced = { ...defaults, ...scenario.advanced };
  await view.context.loadList(scenario.query ?? "", "all", true, advanced);
  assert.equal(view.state.error, "", scenario.name);
  assert.equal(view.requests.length, 1, `${scenario.name}: do not retry without filters`);
  assert.equal(view.requests[0][4], scenario.filter ?? view.context.filterItems[0]);
  assert.equal(view.requests[0][6], scenario.process);
  assert.equal(view.requests[0][5].usageFilter, advanced.usageFilter);
  assert.equal(view.requests[0][5].createTimeFilter, advanced.createTimeFilter);
  assert.equal(view.state.items.length, 0, `${scenario.name}: show the authoritative empty result`);
  assert.equal(view.state.total, 0);
  assert.equal(view.state.hasMore, false);
  const restored = view.context.readWarmClipboardListCache();
  assert.ok(restored, `${scenario.name}: restore empty results and their selected filters`);
  assert.equal(restored.items.length, 0);
  assert.equal(restored.query, scenario.query ?? "");
  assert.equal(restored.advancedFilter.createTimeFilter, advanced.createTimeFilter);
  assert.equal(restored.activeCustomProcessFilterId, scenario.process ? "custom-process" : null);
  passed++;
}

// Network failure must remain an error, not become a successful empty cache.
const failed = fixture({ respond: async () => { throw new Error("fixture offline"); } });
await failed.context.loadList("", "all", true, defaults);
assert.equal(failed.state.error, "fixture offline");
assert.equal(failed.context.readClipboardListCache().items[0].id, "old");
passed++;

// A late empty response must not replace the newer visible results or cache.
let release;
const stale = fixture({ respond: async (_args, index) => index === 1
  ? new Promise(resolve => { release = resolve; })
  : { ...empty, items: [{ id: "new", displayText: "latest" }], total: 1 } });
const pending = stale.context.loadList("old query", "all", true, defaults);
await stale.context.loadList("new query", "all", true, defaults);
release(empty);
await pending;
assert.equal(stale.state.items[0].id, "new");
assert.equal(stale.context.readClipboardListCache().query, "new query");
passed++;
}

// An invalidated detail GET must not poison SourceCache before loadList's
// post-materialization sequence check. Exercise the real delta callback and
// the existing pending-refresh coalescing with a deliberately delayed detail.
let releaseDetails;
let detailStarted;
const waitingForDetails = new Promise(resolve => { detailStarted = resolve; });
const currentItem = { id: "changed", displayText: "new delta content" };
const raced = fixture({
  respond: async () => ({ ...empty, hits: [{ id: "changed" }], total: 1 }),
  hydrate: () => new Promise(resolve => { releaseDetails = resolve; detailStarted(); })
});
const oldRefresh = raced.context.triggerRealtimeRefresh();
await waitingForDetails;
const oldSequence = raced.context.listRequestSeqRef.current;
raced.context.latestQueryRef.current = "new query";
raced.context.onClipChanged({ op: "delta", items: [currentItem] });
assert.ok(raced.context.listRequestSeqRef.current > oldSequence, "delta invalidates before a coalesced refresh starts");
assert.equal(raced.context.refreshPendingRef.current, true);
assert.equal(raced.requests.length, 1, "keep the original pending-refresh coalescing");
releaseDetails([{ id: "changed", displayText: "obsolete detail content" }]);
await oldRefresh;
// The pending production refresh starts without awaiting it; drain its promise
// turns across the VM boundary before checking visible and warm-cache results.
await new Promise(setImmediate);
assert.equal(raced.context.getClipSourceItem("changed").displayText, currentItem.displayText);
assert.equal(raced.state.items[0].displayText, currentItem.displayText);
assert.equal(raced.requests[1][0], "new query", "pending refresh uses the latest search");
assert.equal(raced.context.readClipboardListCache().query, "new query");

await raced.context.loadList("new query", "all", true, defaults);
assert.equal(raced.state.items[0].displayText, currentItem.displayText, "later idsMatch still joins the new delta");
const compatible = await raced.context.materializeClipListFromResponse({ hits: [{ id: "changed" }] },
  async () => { throw new Error("The current cached row needs no hydration"); });
assert.equal(compatible[0].displayText, currentItem.displayText, "existing two-argument callers remain compatible");
const invalid = await raced.context.materializeClipListFromResponse({ items: [{ id: "changed", displayText: "stale full page" }] },
  async () => [], () => false);
assert.equal(invalid.length, 0);
assert.equal(raced.context.getClipSourceItem("changed").displayText, currentItem.displayText, "invalid full pages cannot write the cache either");
passed++;
console.log(`Clipboard list filtering: ${passed} scenarios passed`);
