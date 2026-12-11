// Run from frontend: node scripts/verifyNativeFolderPicker.mjs
// Exercise the real API/bridge modules with a virtual clock. No OS dialog,
// browser, backend, or user clipboard is opened by this regression check.
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { build } from "esbuild";

const compiled = await build({
  stdin: {
    contents: [
      'export { clipApi } from "./src/core/apiClient";',
      'export { callHost } from "./src/bridge/hostClient";'
    ].join("\n"),
    resolveDir: fileURLToPath(new URL("../", import.meta.url)),
    loader: "ts"
  },
  bundle: true,
  write: false,
  format: "iife",
  globalName: "pickerApi",
  define: {
    "import.meta.env.DEV": "false",
    "import.meta.env.PROD": "true",
    "import.meta.env": "{}"
  }
});

const flush = () => new Promise(resolve => setImmediate(resolve));

function virtualClock() {
  const timers = new Map();
  let now = 0, sequence = 0;
  const setTimeout = (fn, delay = 0) => {
    const id = ++sequence;
    timers.set(id, { fn, due: now + Math.max(0, Number(delay)) });
    return id;
  };
  return {
    setTimeout,
    clearTimeout: id => timers.delete(id),
    // Document heartbeats are independent of native dialog execution time.
    setInterval: () => ++sequence,
    clearInterval() {},
    async advance(ms) {
      const end = now + ms;
      for (;;) {
        const next = [...timers.entries()]
          .filter(([, timer]) => timer.due <= end)
          .sort((a, b) => a[1].due - b[1].due || a[0] - b[0])[0];
        if (!next) break;
        now = next[1].due;
        timers.delete(next[0]);
        next[1].fn();
        await flush();
      }
      now = end;
      await flush();
    }
  };
}

function renderer(channel) {
  const clock = virtualClock();
  const requests = [], storage = new Map(), attributes = new Map(), classes = new Set();
  let requestId = 0;
  const window = {
    ...clock,
    location: {
      hostname: "127.0.0.1", port: "28865", origin: "http://127.0.0.1:28865",
      href: "http://127.0.0.1:28865/main/data", pathname: "/main/data", search: "", hash: ""
    },
    __INTELLITOOLS_HOST_BOOT__: {
      hostKind: channel === "tauri-http" ? "tauri" : "dotnet",
      apiPort: channel === "tauri-http" ? 28965 : 28865
    },
    addEventListener() {}, dispatchEvent() {},
    chrome: { webview: {
      postMessage(body) { requests.push({ channel: "webview", body }); },
      addEventListener() {}
    } }
  };
  const context = vm.createContext({
    window, location: window.location, console, URL, URLSearchParams, Blob,
    FormData, DOMException, AbortController,
    navigator: { userAgent: "ClipHost regression fixture" },
    crypto: { randomUUID: () => `picker-fixture-${++requestId}` },
    sessionStorage: {
      getItem: key => storage.get(key) ?? null,
      setItem: (key, value) => storage.set(key, value)
    },
    document: { documentElement: {
      classList: { add: name => classes.add(name), contains: name => classes.has(name) },
      getAttribute: key => attributes.get(key) ?? null,
      setAttribute: (key, value) => attributes.set(key, value)
    } },
    AbortSignal: {
      timeout(ms) {
        const controller = new AbortController();
        clock.setTimeout(() => controller.abort(new DOMException("deadline", "TimeoutError")), ms);
        return controller.signal;
      }
    },
    fetch: async (url, init = {}) => {
      const raw = typeof init.body === "string" ? init.body : await init.body?.text();
      const body = raw ? JSON.parse(raw) : {};
      const request = { channel: "http", url, body, signal: init.signal };
      requests.push(request);
      if (body.method === "host.ping" && body.params?.documentLease === "open") {
        return response({ id: body.id, ok: true, result: { documentId: "picker-document" } });
      }
      return new Promise((resolve, reject) => {
        request.finish = result => resolve(response(
          body.method ? { id: body.id, ok: true, result } : result
        ));
        request.fail = (code, message) => resolve(response({
          id: body.id, ok: false, error: { code, message }
        }));
        const abort = () => reject(init.signal.reason ?? new DOMException("deadline", "AbortError"));
        if (init.signal?.aborted) abort();
        else init.signal?.addEventListener("abort", abort, { once: true });
      });
    }
  });
  vm.runInContext(compiled.outputFiles[0].text, context);
  function response(body) {
    return { ok: true, status: 200, text: async () => JSON.stringify(body), json: async () => body };
  }
  function openings() {
    return requests.filter(request => /^clip\.ui\.pick/.test(request.body.method ?? "") ||
      /\/clip\/ui\/pick-(folder|files|directories)$/.test(request.url ?? ""));
  }
  return {
    api: context.pickerApi,
    clock,
    requests,
    openings,
    finish(request, result) {
      if (request.channel === "webview") {
        window.receiveFromHost({ id: request.body.id, ok: true, result });
      } else request.finish(result);
    },
    fail(request, code) {
      if (request.channel === "webview") {
        window.receiveFromHost({ id: request.body.id, ok: false, error: { code, message: "fixture failure" } });
      } else request.fail(code, "fixture failure");
    },
    assertNoRestReplay() {
      assert.equal(requests.filter(request => /\/clip\/ui\/pick-/.test(request.url ?? "")).length,
        0, `${channel}: an RPC picker must never be replayed through REST`);
    }
  };
}

function observe(promise) {
  const state = { settled: false };
  state.done = promise.then(
    value => Object.assign(state, { settled: true, value }),
    error => Object.assign(state, { settled: true, error })
  );
  return state;
}

for (const channel of ["tauri-http", "csharp-webview"]) {
  // A selection often takes longer than the ordinary 8-second RPC deadline.
  // Synchronous clicks, including a different initial path, share one dialog.
  {
    const view = renderer(channel);
    const first = view.api.clipApi.pickFolder({ initialPath: "C:\\fixture-one" });
    const repeated = view.api.clipApi.pickFolder({ initialPath: "C:\\fixture-two" });
    const third = view.api.clipApi.pickFolder();
    const outcome = observe(first);
    assert.equal(repeated, first, `${channel}: repeated picker calls share the same pending promise`);
    assert.equal(third, first);
    await flush();
    assert.equal(view.openings().length, 1);
    await view.clock.advance(13_000);
    assert.equal(outcome.settled, false, `${channel}: waiting for the user is not an RPC failure`);
    assert.equal(view.openings().length, 1);
    view.assertNoRestReplay();
    view.finish(view.openings()[0], { path: "C:\\chosen", cancelled: false });
    await outcome.done;
    assert.equal(outcome.error, undefined);
    assert.equal(outcome.value.path, "C:\\chosen");
    assert.equal(outcome.value.cancelled, false);
    await view.clock.advance(9_000);
    assert.equal(view.openings().length, 1, `${channel}: a late timer cannot open a second dialog`);
  }
  {
    const view = renderer(channel);
    const cancelled = observe(view.api.clipApi.pickFolder());
    await flush();
    await view.clock.advance(10_000);
    assert.equal(cancelled.settled, false);
    view.finish(view.openings()[0], { path: null, cancelled: true });
    await cancelled.done;
    assert.equal(cancelled.value.cancelled, true);
    await view.clock.advance(10_000);
    assert.equal(view.openings().length, 1, `${channel}: cancellation does not cause a replacement dialog`);
    const reopened = observe(view.api.clipApi.pickFolder({ initialPath: "C:\\next" }));
    await flush();
    assert.equal(view.openings().length, 2, `${channel}: cancelling clears the pending picker`);
    view.finish(view.openings()[1], { path: "C:\\next", cancelled: false });
    await reopened.done;
    assert.equal(reopened.value.path, "C:\\next");
    view.assertNoRestReplay();
  }
  for (const [apiMethod, rpcMethod] of [
    ["pickFiles", "clip.ui.pickFiles"], ["pickDirectories", "clip.ui.pickDirectories"]
  ]) {
    const view = renderer(channel);
    const outcome = observe(view.api.clipApi[apiMethod]({ initialPath: "C:\\fixture" }));
    await flush();
    assert.equal(view.openings()[0].body.method, rpcMethod);
    await view.clock.advance(13_000);
    assert.equal(outcome.settled, false, `${channel}: ${apiMethod} also waits for user input`);
    assert.equal(view.openings().length, 1);
    view.finish(view.openings()[0], { paths: ["C:\\selected"], cancelled: false });
    await outcome.done;
    assert.deepEqual(Array.from(outcome.value.paths), ["C:\\selected"]);
    view.assertNoRestReplay();
  }
  {
    const view = renderer(channel);
    const outcome = observe(view.api.callHost("clip.config.get"));
    await flush();
    await view.clock.advance(7_999);
    assert.equal(outcome.settled, false, `${channel}: ordinary RPC must not time out early`);
    await view.clock.advance(1);
    await outcome.done;
    assert.equal(outcome.error?.code, "RPC_UNAVAILABLE", `${channel}: ordinary RPC still times out at 8s`);
    assert.equal(view.openings().length, 0);
  }
  {
    const view = renderer(channel);
    const failed = observe(view.api.clipApi.pickFolder());
    await flush();
    view.fail(view.openings()[0], "RPC_UNAVAILABLE");
    await failed.done;
    assert.equal(failed.error?.code, "RPC_UNAVAILABLE");
    view.assertNoRestReplay();
    const retry = observe(view.api.clipApi.pickFolder());
    await flush();
    assert.equal(view.openings().length, 2, `${channel}: an explicit failure releases the pending promise`);
    view.finish(view.openings()[1], { path: null, cancelled: true });
    await retry.done;
    assert.equal(retry.value.cancelled, true);
  }
  console.log(`${channel}: delayed selection, cancellation/reopen, repeat-click merging, file/directory picks, ordinary timeout, and error recovery passed`);
}
