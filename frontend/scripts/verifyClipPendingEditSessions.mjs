/** Run with: node --experimental-strip-types scripts/verifyClipPendingEditSessions.mjs */
import { ClipPendingEditSessions } from "../src/core/clipPendingEditSessions.ts";

const editorSaveOnly = process.argv.includes("--editor-save-only");
const favoriteSaveOnly = process.argv.includes("--favorite-save-only");

function check(value, message) {
  if (!value) throw new Error(message);
}

function deferred() {
  let resolve;
  const promise = new Promise((done) => { resolve = done; });
  return { promise, resolve };
}

async function run() {
  let serial = 0;
  const released = [];
  const sessions = new ClipPendingEditSessions(
    async (id) => `${id}-${++serial}`,
    async (token) => { released.push(token); }
  );

  // A → B → A while B waits to save A: A's second load keeps the first token alive.
  const firstA = await sessions.begin("A");
  await sessions.begin("B");
  const aWrite = deferred();
  let aActiveLoads = 0;
  const staleBClose = sessions.end("A", () => aWrite.promise, () => aActiveLoads === 0);
  aActiveLoads = 1;
  const secondA = sessions.begin("A");
  aWrite.resolve();
  await staleBClose;
  check(await secondA === firstA, "A was re-registered or released while active again");
  check(released.length === 0, "stale B released the active A editor");

  // When A becomes inactive before close, a new A waits for DELETE and gets a fresh token.
  aActiveLoads = 0;
  const deleteGate = deferred();
  const waitingClose = sessions.end("A", () => deleteGate.promise, () => true);
  const nextA = sessions.begin("A");
  check(sessions.closing("A") !== undefined, "close was not published before await");
  deleteGate.resolve();
  await waitingClose;
  check(await nextA !== firstA, "new A reused a deleted owner token");
  check(released.length === 1 && released[0] === firstA, "old A was not released once");

  // A lost DELETE response is uncertain: a new draft receives a new token, leaving the old
  // host owner pending if it still exists.
  let failDelete = true;
  const uncertain = new ClipPendingEditSessions(
    async (id) => `${id}-${++serial}`,
    async () => { if (failDelete) throw new Error("network lost"); }
  );
  const old = await uncertain.begin("A");
  const uncertainClose = uncertain.end("A", async () => undefined, () => true);
  const recoveredOpen = uncertain.begin("A");
  await uncertainClose.catch(() => undefined);
  failDelete = false;
  check(await recoveredOpen !== old, "uncertain DELETE reused an unsafe token");

  // A later reopen after the failed response must also get a new owner. There may no
  // longer be a closing promise for begin() to observe at that point.
  const lateOld = await uncertain.begin("late");
  failDelete = true;
  await uncertain.end("late", async () => undefined, () => true).catch(() => undefined);
  failDelete = false;
  check(await uncertain.begin("late") !== lateOld,
    "later reopen reused a token after an uncertain DELETE");
}

if (!editorSaveOnly && !favoriteSaveOnly) await run();
// The same coordinator is used by the favorite editor, with favor IDs registered by a
// different host endpoint. Verify a failed DELETE cannot hand a stale favorite owner to a
// rapid A → B → A switch, and no unrelated favorite owner is released.
async function runFavorite() {
  let serial = 0;
  const released = [];
  let failDelete = false;
  const sessions = new ClipPendingEditSessions(
    async (id) => `favor-${id}-${++serial}`,
    async (token) => {
      if (failDelete) throw new Error("DELETE response lost");
      released.push(token);
    }
  );

  const firstA = await sessions.begin("A");
  const firstB = await sessions.begin("B");
  const write = deferred();
  let activeALoads = 0;
  const closeA = sessions.end("A", () => write.promise, () => activeALoads === 0);
  activeALoads = 1;
  const returnA = sessions.begin("A");
  write.resolve();
  await closeA;
  check(await returnA === firstA, "favorite A lost its pending owner during A → B → A");
  check(sessions.has("B") && released.length === 0,
    "favorite B or active A was released by the stale close");

  activeALoads = 0;
  failDelete = true;
  const uncertainClose = sessions.end("A", async () => undefined, () => true);
  const afterUnknownDelete = sessions.begin("A");
  await uncertainClose.catch(() => undefined);
  check(await afterUnknownDelete !== firstA,
    "favorite A reused a token after an uncertain DELETE");
  check(sessions.has("B") && await sessions.begin("B") === firstB,
    "favorite B changed during A's uncertain DELETE");
}

if (!editorSaveOnly && !favoriteSaveOnly) {
  await runFavorite();
  console.log("Clip pending edit session race checks passed");
}

async function runEditorSaveRaces(favoriteMode = false) {
  const { default: assert } = await import("node:assert/strict");
  const { readFileSync } = await import("node:fs");
  const { default: vm } = await import("node:vm");
  const { default: ts } = await import("typescript");
  const componentName = favoriteMode ? "FavoriteItemEditorPanel" : "ClipItemEditorPanel";
  const text = readFileSync(new URL(`../src/ui/${componentName}.tsx`, import.meta.url), "utf8");
  const source = ts.createSourceFile(`${componentName}.tsx`, text, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
  const functions = source.statements.filter(ts.isFunctionDeclaration);
  const component = functions.find(fn => fn.name?.text === componentName);
  assert.ok(component?.body, "the fixture must execute the production editor component");
  const surfaceReturn = component.body.statements.find(ts.isReturnStatement);
  assert.ok(surfaceReturn);
  // Keep every production hook, effect and continuation; replace only the JSX surface
  // with access to the event handlers and state that a real input/button would use.
  const executable = functions.filter(fn => fn !== component).map(fn => fn.getText(source)).join("\n")
    + "\n" + text.slice(component.getStart(source), surfaceReturn.getStart(source))
    + `return { ${favoriteMode ? "persistDrafts" : "handleSave, leaveWithAutosave"}, setDraftTitle, setDraftBody,
        detail, draftsSnapshot, saving, saveError, loadError };\n}`;
  const compiled = ts.transpileModule(executable, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS }
  }).outputText;

  const item = id => ({ id, kind: "TextClipItem", title: id, bodyText: `${id} original`, revision: `${id}-0` });
  function renderer(initialId) {
    const hooks = [];
    const requests = [];
    const previewWrites = [];
    const rows = new Map(["A", "B"].map(id => [id, item(id)]));
    const timers = new Map();
    let cursor = 0, dirty = true, mounted = true, timerId = 0, sessionId = 0;
    let panel, props, effects = [], closes = 0;
    const sameDeps = (left, right) => left && right && left.length === right.length
      && left.every((value, i) => Object.is(value, right[i]));
    const memo = (make, deps) => {
      const i = cursor++;
      if (!hooks[i] || !sameDeps(hooks[i].deps, deps)) hooks[i] = { value: make(), deps };
      return hooks[i].value;
    };
    const context = vm.createContext({
      exports: {}, console, ClipPendingEditSessions,
      useState(initial) {
        const i = cursor++;
        if (!hooks[i]) {
          const state = { value: typeof initial === "function" ? initial() : initial };
          state.set = next => {
            if (!mounted) return;
            const value = typeof next === "function" ? next(state.value) : next;
            if (!Object.is(value, state.value)) { state.value = value; dirty = true; }
          };
          hooks[i] = state;
        }
        return [hooks[i].value, hooks[i].set];
      },
      useRef(initial) {
        const i = cursor++;
        if (!hooks[i]) hooks[i] = { current: initial };
        return hooks[i];
      },
      useMemo: memo,
      useCallback: (callback, deps) => memo(() => callback, deps),
      useEffect(callback, deps) {
        const i = cursor++;
        if (!hooks[i] || !sameDeps(hooks[i].deps, deps)) {
          const record = { deps, cleanup: hooks[i]?.cleanup, callback };
          hooks[i] = record;
          effects.push(record);
        }
      },
      useBodyEditorLanguageOnOpen: () => "plaintext",
      supportsBodyEditing: kind => kind === "TextClipItem",
      supportsHtmlTabs: () => false, supportsImTab: () => false, supportsQqTab: () => false,
      cloneImRichSegments: segments => structuredClone(segments),
      stripInternalFavoriteMarker: value => value,
      isComposingKeyboardEvent: () => false,
      setTimeout(callback) { const id = ++timerId; timers.set(id, callback); return id; },
      clearTimeout(id) { timers.delete(id); },
      window: { addEventListener() {}, removeEventListener() {} },
      clipApi: {
        createWebSession: async id => ({ sessionId: `${id}-${++sessionId}` }),
        createFavorEditWebSession: async id => ({ sessionId: `${id}-${++sessionId}` }),
        deleteWebSession: async () => {},
        detail: async id => structuredClone(rows.get(id)),
        getFavorite: async id => structuredClone(rows.get(id)),
        updateFavorite(id, patch) { return this.patchItem(id, patch); },
        patchItem(id, patch) {
          let resolve, reject;
          const promise = new Promise((done, fail) => { resolve = done; reject = fail; });
          requests.push({ id, patch: structuredClone(patch),
            resolve(overrides = {}) {
              const { expectedRevision, ...fields } = patch;
              const next = { ...rows.get(id), ...fields, revision: `${id}-${requests.length}`, ...overrides };
              rows.set(id, next);
              resolve(structuredClone(next));
            }, reject });
          return promise;
        }
      }
    });
    vm.runInContext(compiled, context);
    props = { itemId: initialId, persistAfterSave: !favoriteMode, enableEscapeClose: true,
      onClose: () => { closes++; }, onSaved: () => {},
      onPreviewDetailChange(next) {
        previewWrites.push(next);
        props = { ...props, previewDetail: next };
        dirty = true;
      }
    };
    function render() {
      cursor = 0; dirty = false; effects = [];
      panel = context.exports[componentName](props);
      for (const effect of effects) {
        effect.cleanup?.();
        effect.cleanup = effect.callback();
      }
    }
    return {
      requests,
      previewWrites,
      get panel() { return panel; },
      get closes() { return closes; },
      async settle() {
        // Host promises and VM async continuations both drain before the next task.
        await new Promise(setImmediate);
        while (mounted && dirty) render();
      },
      select(id) { props = { ...props, itemId: id }; dirty = true; render(); },
      preview(detail) { props = { ...props, previewMode: true, previewDetail: detail }; dirty = true; render(); },
      unmount() { mounted = false; for (const hook of hooks) hook.cleanup?.(); },
      render
    };
  }

  if (favoriteMode) {
    // The body remains editable during a save. A queued close must not discard a
    // later edit or let the first request clear the queued close's saving state.
    {
      const view = renderer("A");
      view.render(); await view.settle();
      view.panel.setDraftBody("first favorite edit"); await view.settle();
      const save = view.panel.persistDrafts(false); await view.settle();
      view.panel.setDraftBody("second favorite edit"); await view.settle();
      const close = view.panel.persistDrafts(true); await view.settle();
      view.requests[0].resolve({ revision: "A-1" }); await save; await view.settle();
      assert.equal(view.panel.saving, true);
      assert.equal(view.requests[1].patch.bodyText, "second favorite edit");
      assert.equal(view.requests[1].patch.expectedRevision, "A-1");
      view.panel.setDraftBody("third favorite edit"); await view.settle();
      view.requests[1].resolve({ revision: "A-2" }); await close; await view.settle();
      assert.equal(view.panel.detail.revision, "A-2");
      assert.equal(view.panel.draftsSnapshot.draftBody, "third favorite edit");
      assert.equal(view.closes, 0, "closing must retain new favorite input");
      const finalSave = view.panel.persistDrafts(false); await view.settle();
      assert.equal(view.requests[2].patch.expectedRevision, "A-2");
      view.requests[2].resolve({ revision: "A-3" }); await finalSave; await view.settle();
      assert.equal(view.panel.detail.bodyText, "third favorite edit");
      await view.panel.persistDrafts(true); await view.settle();
      assert.equal(view.closes, 1);
      assert.equal(view.requests.length, 3);
    }

    // A -> B -> A is a new selection lifetime even when its owner/draft is reused.
    // A later failure must preserve the older successful per-ID revision for retry.
    {
      const view = renderer("A");
      view.render(); await view.settle();
      view.panel.setDraftBody("submitted favorite A"); await view.settle();
      const closeA = view.panel.persistDrafts(true); await view.settle();
      view.select("B"); view.select("A"); await view.settle();
      view.panel.setDraftBody("returned favorite A draft"); await view.settle();
      view.requests[0].resolve({ revision: "A-1" }); await closeA; await view.settle();
      assert.equal(view.panel.detail.revision, "A-0");
      assert.equal(view.panel.draftsSnapshot.draftBody, "returned favorite A draft");
      assert.equal(view.closes, 0);
      const failedSave = view.panel.persistDrafts(false); await view.settle();
      assert.equal(view.requests[1].patch.expectedRevision, "A-1");
      view.requests[1].reject(new Error("favorite retry needed")); await failedSave; await view.settle();
      const retry = view.panel.persistDrafts(false); await view.settle();
      assert.equal(view.requests[2].patch.expectedRevision, "A-1");
      assert.equal(view.requests[2].patch.bodyText, "returned favorite A draft");
      view.requests[2].resolve({ revision: "A-2" }); await retry; await view.settle();
      assert.equal(view.panel.detail.revision, "A-2");
      assert.equal(view.panel.saveError, "");
    }

    // A same-ID preview document has a different lifetime from the live host item.
    // Its old host reply cannot replace preview detail; preview callbacks stay sync.
    {
      const view = renderer("A");
      view.render(); await view.settle();
      view.panel.setDraftBody("live favorite A write"); await view.settle();
      const oldSave = view.panel.persistDrafts(true); await view.settle();
      view.preview({ ...item("A"), bodyText: "preview A document", revision: "preview-1" });
      await view.settle();
      view.requests[0].resolve({ revision: "A-1" }); await oldSave; await view.settle();
      assert.equal(view.panel.detail.revision, "preview-1");
      assert.equal(view.panel.draftsSnapshot.draftBody, "preview A document");
      assert.equal(view.closes, 0);
      view.panel.setDraftBody("edited preview document"); await view.settle();
      const previewSave = view.panel.persistDrafts(false);
      assert.equal(view.previewWrites.length, 1, "preview callback must run synchronously");
      await previewSave; await view.settle();
      assert.equal(view.panel.detail.bodyText, "edited preview document");
      assert.equal(view.requests.length, 1, "preview must not write a host item");
    }

    // A failed old save cannot put its error on B after B's selection load cleared it.
    {
      const view = renderer("A");
      view.render(); await view.settle();
      view.panel.setDraftBody("old favorite A input"); await view.settle();
      const oldSave = view.panel.persistDrafts(true); await view.settle();
      view.select("B"); await view.settle();
      view.requests[0].reject(new Error("old A failed")); await oldSave; await view.settle();
      assert.equal(view.panel.detail.id, "B");
      assert.equal(view.panel.draftsSnapshot.draftBody, "B original");
      assert.equal(view.panel.saveError, "");
      assert.equal(view.panel.saving, false);
      assert.equal(view.closes, 0);
    }
    console.log("Favorite editor delayed save/close: 4 scenarios passed");
    return;
  }

  // Real input setters re-render the production component, which updates draftsRef.
  // A second close waits for the first write and cannot let its older finally clear
  // the second request's saving state. A third edit must survive the close reply.
  {
    const view = renderer("A");
    view.render(); await view.settle();
    view.panel.setDraftBody("first edit"); await view.settle();
    const save = view.panel.handleSave(); await view.settle();
    assert.equal(view.requests[0].patch.expectedRevision, "A-0");
    view.panel.setDraftBody("second edit"); await view.settle();
    const close = view.panel.leaveWithAutosave(); await view.settle();
    view.requests[0].resolve({ revision: "A-1" }); await save; await view.settle();
    assert.equal(view.panel.saving, true, "the old save must not clear a newer close's saving state");
    assert.equal(view.panel.draftsSnapshot.draftBody, "second edit");
    assert.equal(view.requests[1].patch.bodyText, "second edit");
    assert.equal(view.requests[1].patch.expectedRevision, "A-1");
    view.panel.setDraftBody("third edit"); await view.settle();
    view.requests[1].resolve({ revision: "A-2" }); await close; await view.settle();
    assert.equal(view.panel.detail.revision, "A-2");
    assert.equal(view.panel.draftsSnapshot.draftBody, "third edit");
    assert.equal(view.closes, 0, "a close reply must retain input typed while it waited");
    const finalSave = view.panel.handleSave(); await view.settle();
    assert.equal(view.requests[2].patch.bodyText, "third edit");
    assert.equal(view.requests[2].patch.expectedRevision, "A-2");
    view.requests[2].resolve({ revision: "A-3" }); await finalSave; await view.settle();
    assert.equal(view.panel.detail.bodyText, "third edit");
    assert.equal(view.panel.saving, false);
    const unchangedClose = view.panel.leaveWithAutosave(); await unchangedClose; await view.settle();
    assert.equal(view.requests.length, 3, "a clean close must not send another PATCH");
    assert.equal(view.closes, 1);
  }

  // A successful older save is still the revision baseline when a newer queued
  // close fails. Retrying must use that committed version and keep the new draft.
  {
    const view = renderer("A");
    view.render(); await view.settle();
    view.panel.setDraftBody("committed first edit"); await view.settle();
    const save = view.panel.handleSave(); await view.settle();
    view.panel.setDraftBody("second edit to retry"); await view.settle();
    const close = view.panel.leaveWithAutosave(); await view.settle();
    view.requests[0].resolve({ revision: "A-1" }); await save; await view.settle();
    assert.equal(view.panel.detail.revision, "A-1");
    assert.equal(view.panel.saving, true);
    view.requests[1].reject(new Error("close failed")); await close; await view.settle();
    assert.equal(view.panel.saveError, "close failed");
    assert.equal(view.panel.draftsSnapshot.draftBody, "second edit to retry");
    assert.equal(view.closes, 0);
    const retry = view.panel.handleSave(); await view.settle();
    assert.equal(view.requests[2].patch.expectedRevision, "A-1");
    assert.equal(view.requests[2].patch.bodyText, "second edit to retry");
    view.requests[2].resolve({ revision: "A-2" }); await retry; await view.settle();
    assert.equal(view.panel.detail.revision, "A-2");
    assert.equal(view.panel.saveError, "");
  }

  // The daily inline editor allows selecting B while A's close is saving. Run that
  // actual load/selection path: the old close cannot dismiss or overwrite B.
  {
    const view = renderer("A");
    view.render(); await view.settle();
    view.panel.setDraftBody("save A before switching"); await view.settle();
    const closeA = view.panel.leaveWithAutosave(); await view.settle();
    view.select("B"); await view.settle();
    view.requests[0].resolve({ revision: "A-1" }); await closeA; await view.settle();
    assert.equal(view.closes, 0);
    assert.equal(view.panel.detail.id, "B");
    assert.equal(view.panel.draftsSnapshot.draftBody, "B original");
    assert.equal(view.panel.saveError, "");
    assert.equal(view.panel.saving, false);
  }

  // Returning to A creates a new selection lifetime even when it reuses its draft.
  // Its older save must not install its revision, normalize new input, or close it.
  {
    const view = renderer("A");
    view.render(); await view.settle();
    view.panel.setDraftBody("submitted A"); await view.settle();
    const closeA = view.panel.leaveWithAutosave(); await view.settle();
    view.select("B"); view.select("A"); await view.settle();
    view.panel.setDraftBody("returned A draft"); await view.settle();
    view.requests[0].resolve({ revision: "A-1" }); await closeA; await view.settle();
    assert.equal(view.panel.detail.revision, "A-0", "a prior selection lifetime must not replace the baseline");
    assert.equal(view.panel.draftsSnapshot.draftBody, "returned A draft");
    assert.equal(view.closes, 0);
    const saveA = view.panel.handleSave(); await view.settle();
    assert.equal(view.requests[1].patch.expectedRevision, "A-1", "pendingWrites must retain the committed revision");
    view.requests[1].reject(new Error("new A save failed")); await saveA; await view.settle();
    assert.equal(view.panel.detail.revision, "A-0", "the old lifetime reply must remain excluded from UI state");
    assert.equal(view.panel.saveError, "new A save failed");
    assert.equal(view.panel.draftsSnapshot.draftBody, "returned A draft");
    const retryA = view.panel.handleSave(); await view.settle();
    assert.equal(view.requests[2].patch.expectedRevision, "A-1", "failure must retain the prior lifetime's committed baseline");
    assert.equal(view.requests[2].patch.bodyText, "returned A draft");
    view.requests[2].resolve({ revision: "A-2" }); await retryA; await view.settle();
    assert.equal(view.panel.detail.revision, "A-2");
    assert.equal(view.panel.saveError, "");
  }
  console.log("Clip editor delayed save/close: 4 scenarios passed");
}

if (favoriteSaveOnly) await runEditorSaveRaces(true);
else {
  await runEditorSaveRaces();
  if (!editorSaveOnly) await runEditorSaveRaces(true);
}
