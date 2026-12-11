// Exercise the production page's event handler and layout effects without desktop input.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import ts from "typescript";

function surface(source = new URL("../src/ui/QuickPasteOverlayPage.tsx", import.meta.url)) {
  const slots = [], pending = [], frames = new Map(), acknowledgements = [], resets = [];
  let cursor = 0, dirty = true, tree, frameId = 0, hides = 0;
  const hooks = {
    useState(initial) {
      const slot = slots[cursor++] ??= { value: typeof initial === "function" ? initial() : initial };
      slot.set ??= value => {
        const next = typeof value === "function" ? value(slot.value) : value;
        if (!Object.is(next, slot.value)) { slot.value = next; dirty = true; }
      };
      return [slot.value, slot.set];
    },
    useRef(initial) { return slots[cursor++] ??= { current: initial }; },
    useMemo(factory, deps) {
      const index = cursor++, previous = slots[index];
      if (previous && deps.every((v, i) => Object.is(v, previous.deps[i]))) return previous.value;
      return (slots[index] = { value: factory(), deps }).value;
    },
    useCallback(fn, deps) { return hooks.useMemo(() => fn, deps); },
    useEffect(effect, deps) {
      const index = cursor++, previous = slots[index];
      if (previous && deps.every((v, i) => Object.is(v, previous.deps[i]))) return;
      const slot = slots[index] = { deps };
      pending.push(() => { previous?.cleanup?.(); slot.cleanup = effect(); });
    }
  };
  hooks.useLayoutEffect = hooks.useEffect;
  const rect = (left, top, width, height) => ({ left, top, width, height, right: left + width, bottom: top + height });
  const clusterStyle = new Proxy({}, { set(target, key, value) {
    if (key === "visibility" && value === "hidden") hides++;
    target[key] = value; return true;
  } });
  const cluster = { style: clusterStyle };
  const panel = { getBoundingClientRect: () => rect(16, 16, 380, 360),
    querySelector: () => ({ getBoundingClientRect: () => rect(16, 40, 380, 40) }) };
  const preview = { getBoundingClientRect: () => rect(404, 16, 240, 180) };
  const root = { clientWidth: 820, clientHeight: 620, addEventListener() {}, removeEventListener() {} };
  const jsx = (type, props, key) => ({ type, props: props ?? {}, key });
  const window = { innerWidth: 820, innerHeight: 620, addEventListener() {}, removeEventListener() {} };
  const context = vm.createContext({
    window, document: { documentElement: { classList: { add() {}, remove() {} } } },
    console: { log: (...args) => { if (args[0].includes("resetPlacementForNewSession")) resets.push(args[1]); } },
    requestAnimationFrame: fn => { const id = ++frameId; frames.set(id, fn); return id; },
    cancelAnimationFrame: id => frames.delete(id),
    ResizeObserver: class { observe() {} disconnect() {} }
  });
  const require = name => {
    if (name === "react") return hooks;
    if (name === "react/jsx-runtime") return { jsx, jsxs: jsx };
    if (name === "../core/apiClient") return { clipApi: {
      getConfig: async () => ({}),
      getPinOverlayStatus: async () => ({ snipasteAvailable: false, pixPinAvailable: false })
    } };
    if (name === "../core/clipHostWindowBridge") return {
      postQuickPastePlacementReady: (...args) => acknowledgements.push(args)
    };
    if (name === "../core/clipHostEnvironment") return { isDevPreviewShellEnabled: () => false };
    if (name === "../core/clipThemePalette") return { CeaClipThemeChangeEvent: "theme" };
    if (name === "../core/uiThemeMode") return { applyUiThemeModeToDocument() {} };
    if (name === "../core/quickPasteDisplayIndex") return {
      getQuickPasteDisplayIndex: (_items, index) => ({ displayNumber: index + 1, isPinned: false }),
      stepQuickPasteActiveIndex: (prev, delta, count) => (prev + delta + count) % count
    };
    if (name === "../core/quickPasteArmedAction") return { deserializeQuickPasteArmedActionFromState: () => null };
    if (name === "../core/quickPasteRowActions") return {
      parseQuickPasteRowActionsConfig: () => ({}), listQuickPasteRowActions: () => []
    };
    if (name === "../core/quickPastePinOverlay") return { resolveDefaultPinOverlayProvider: () => null };
    if (name === "./QuickPasteDetailPreview") return {
      QuickPasteDetailPreview: () => null, resolveQuickPastePreviewMode: () => "text"
    };
    if (name === "./QuickPasteItemRow") return { QuickPasteItemRow: () => null };
    if (name === "./quickPasteDevPreview") return {};
    throw Error(`Unexpected production dependency: ${name}`);
  };
  const exports = {};
  const code = ts.transpileModule(readFileSync(source, "utf8"), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS, jsx: ts.JsxEmit.ReactJSX }
  }).outputText;
  vm.runInContext(`(function(exports,require){${code}\n})`, context)(exports, require);
  function bind(node) {
    if (!node || typeof node !== "object") return;
    if (Array.isArray(node)) { node.forEach(bind); return; }
    const cls = node.props.className ?? "";
    const dom = cls.startsWith("quick-paste-overlay-root") ? root
      : cls.startsWith("quick-paste-overlay-cluster") ? cluster
      : cls === "quick-paste-overlay-panel" ? panel
      : cls.startsWith("quick-paste-overlay-preview-slot") ? preview : null;
    if (dom && node.props.ref) node.props.ref.current = dom;
    if (dom === cluster) Object.assign(clusterStyle, node.props.style);
    bind(node.props.children);
  }
  function flush() {
    for (let pass = 0; dirty || pending.length; pass++) {
      assert.ok(pass < 40, "production layout must settle");
      if (dirty) { dirty = false; cursor = 0; tree = exports.QuickPasteOverlayPage(); bind(tree); }
      pending.splice(0).forEach(fn => fn());
    }
  }
  flush();
  return {
    resets, acknowledgements, clusterStyle,
    get hides() { return hides; },
    get tree() { return tree; },
    send(detail) { window.__clipHostQuickPasteDeliver(detail); flush(); },
    frame() { const work = [...frames.values()]; frames.clear(); work.forEach(fn => fn()); flush(); }
  };
}

const items = Array.from({ length: 12 }, (_, i) => ({ id: String(i), summary: `Row ${i}` }));
const state = (stateRevision, activeIndex, sessionRevision = 1) => ({
  visible: true, stateRevision, sessionRevision, activeIndex, items,
  overlayWidthPx: 820, overlayHeightPx: 620, hostDpiScaleX: 1,
  overlayLeftPx: 0, overlayTopPx: 0, anchorScreenX: 80, anchorScreenY: 80,
  workAreaLeftPx: 0, workAreaTopPx: 0, clusterOffsetLeftPx: 16, clusterOffsetTopPx: 16
});
const view = surface(process.argv[2]);
view.send(state(1, 0));
const initialHides = view.hides;
// An update before initial layout finishes must preserve the surface and acknowledge the latest revision.
view.send(state(2, 1));
assert.equal(view.hides, initialHides, "selection must not hide the cluster, even before the first ready frame");
view.frame(); view.frame();
assert.equal(view.acknowledgements.at(-1)[0], 2);
const openedHides = view.hides;
for (let revision = 3; revision <= 35; revision++) {
  view.send(state(revision, revision % items.length));
  assert.equal(view.clusterStyle.visibility, "visible");
  assert.equal(view.hides, openedHides, "rapid selection must keep the list/preview surface visible");
}
assert.equal(view.resets.length, 1);
view.send({ ...state(36, 0), visible: false });
assert.equal(view.tree, null);
view.send(state(37, 0, 37));
assert.equal(view.resets.length, 2, "reopening still performs protected initial placement");
const newHides = view.hides;
view.send(state(38, 1, 37));
view.send(state(35, 3));
assert.equal(view.hides, newHides, "stale state cannot reset the new session");
view.send(state(39, 0, 39));
assert.equal(view.resets.length, 3, "a new session must be recognized even if the hidden push was coalesced");
// The C# payload has no sessionRevision and still uses stateRevision as its session ID.
const csharp = surface();
const legacy = state(1, 0); delete legacy.sessionRevision;
csharp.send(legacy); csharp.frame(); csharp.frame();
const legacyHides = csharp.hides;
csharp.send({ ...legacy, activeIndex: 1 });
assert.equal(csharp.hides, legacyHides);
csharp.send({ ...legacy, stateRevision: 2 });
assert.equal(csharp.resets.length, 2);
console.log("QuickPaste surface: rapid selection, pending placement, stale state, reopening and C# compatibility passed.");
