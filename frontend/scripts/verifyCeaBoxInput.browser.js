async (page) => {
  // Run with playwright-cli run-code --filename frontend/scripts/verifyCeaBoxInput.browser.js.
  // Uses the current tab's origin, fixture content, browser editing and Chromium CDP.
  // Does not read/write the system clipboard, execute results, or take screenshots.
  const current = new URL(page.url());
  if (!/^https?:$/.test(current.protocol)) throw new Error("Open the design preview before running this script.");
  const startUrl = new URL("/dev/gpui-alignment?view=ceabox&theme=dark", current.origin).href;
  const input = page.getByRole("combobox", { name: "聚合搜索", exact: true });
  const stage = page.getByRole("region", { name: "CeaBox 聚合搜索设计预览", exact: true });
  const checks = [];
  let cdp;

  const assert = (condition, message) => { if (!condition) throw new Error(message); };
  const routeQuery = () => new URL(page.url()).searchParams.get("query") ?? "";
  const snapshot = async () => {
    const state = await input.evaluate((element) => ({
      value: element.value,
      focused: document.activeElement === element,
      start: element.selectionStart,
      end: element.selectionEnd,
    }));
    return { ...state, query: routeQuery() };
  };
  const waitValue = async (value) => {
    await page.waitForFunction((expected) => {
      const element = document.querySelector('input[aria-label="聚合搜索"]');
      return element?.value === expected;
    }, value);
  };
  const waitQuery = async (value) => {
    await page.waitForURL((url) => (url.searchParams.get("query") ?? "") === value);
  };
  const waitParam = async (key, value) => {
    await page.waitForURL((url) => url.searchParams.get(key) === value);
  };
  const painted = async () => {
    // Wait for rendering, not an arbitrary delay; catches deferred router echoes.
    await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  };
  const expectEditing = async (value, position = value.length) => {
    await waitValue(value);
    await waitQuery(value);
    const state = await snapshot();
    assert(state.focused, "Search input lost focus during text editing.");
    assert(state.start === position && state.end === position,
      `Caret moved unexpectedly: expected ${position}, got ${state.start}:${state.end}.`);
    return state;
  };
  const expectOpenWithoutExecution = async () => {
    assert(await stage.isVisible(), "CeaBox closed during composition.");
    const executed = stage.getByRole("status").filter({ hasText: /^已(?:打开|粘贴|运行)「/ });
    assert(await executed.count() === 0, "A result executed during composition.");
    assert(await page.getByRole("button", { name: "重新打开", exact: true }).count() === 0,
      "CeaBox closed during composition.");
  };
  const fresh = async (query = "") => {
    // Independent page state prevents one failed composition from hiding later failures.
    const url = new URL(startUrl);
    if (query) url.searchParams.set("query", query);
    await page.goto(url.href);
    await input.waitFor({ state: "visible" });
    await waitValue(query);
    await waitQuery(query);
    await input.focus();
  };
  const run = async (name, body) => {
    try {
      const details = await body();
      checks.push({ name, ok: true, ...(details ? { details } : {}) });
    } catch (error) {
      let observed;
      try { observed = await snapshot(); } catch { observed = { url: page.url(), inputUnavailable: true }; }
      checks.push({ name, ok: false, error: String(error?.message ?? error), observed });
    }
  };
  const composition = async (text) => {
    await cdp.send("Input.imeSetComposition", {
      text, selectionStart: text.length, selectionEnd: text.length,
    });
    await painted();
    return snapshot();
  };

  try {
    cdp = await page.context().newCDPSession(page);

    await run("ordinary characters and caret", async () => {
      await fresh();
      let expected = "";
      for (const character of "abc") {
        await input.pressSequentially(character);
        expected += character;
        await expectEditing(expected);
      }
      return snapshot();
    });

    await run("Latin IME commits abc exactly once", async () => {
      await fresh();
      const samples = [];
      for (const text of ["a", "ab", "abc"]) samples.push(await composition(text));
      await cdp.send("Input.insertText", { text: "abc" });
      // This sequence produced ababcabc before the controlled-input fix.
      await expectEditing("abc");
      assert(samples.every((sample) => sample.query === ""), "Composition updates wrote an intermediate URL query.");
      assert(samples.every((sample) => sample.focused), "Latin composition interrupted input focus.");
      await expectOpenWithoutExecution();
      return { samples, final: await snapshot() };
    });

    await run("Chinese IME xi to xiang to 项目", async () => {
      await fresh();
      const samples = [];
      for (const text of ["xi", "xiang", "项目"]) samples.push(await composition(text));
      await cdp.send("Input.insertText", { text: "项目" });
      await expectEditing("项目");
      assert(samples.every((sample) => sample.query === ""), "Chinese composition updates wrote an intermediate URL query.");
      assert(samples.every((sample) => sample.focused), "Chinese composition interrupted input focus.");
      await expectOpenWithoutExecution();
      return { samples, final: await snapshot() };
    });

    await run("IME Enter and Escape do not execute or close", async () => {
      await fresh();
      await composition("a");
      // A composing Enter uses the browser's IME key code; no native text/clipboard is sent.
      await cdp.send("Input.dispatchKeyEvent", {
        type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 229, nativeVirtualKeyCode: 229,
      });
      await cdp.send("Input.dispatchKeyEvent", {
        type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 229, nativeVirtualKeyCode: 229,
      });
      await painted();
      await expectOpenWithoutExecution();
      await composition("xiang");
      await cdp.send("Input.dispatchKeyEvent", {
        type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27, nativeVirtualKeyCode: 27,
      });
      await cdp.send("Input.dispatchKeyEvent", {
        type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27, nativeVirtualKeyCode: 27,
      });
      await painted();
      await expectOpenWithoutExecution();
      await cdp.send("Input.imeSetComposition", { text: "", selectionStart: 0, selectionEnd: 0 });
      return { open: true, noExecution: true };
    });

    await run("delete, middle insertion and selection replacement", async () => {
      await fresh();
      await input.fill("abcdef");
      await expectEditing("abcdef");
      await input.press("End");
      await input.press("Backspace");
      await expectEditing("abcde");
      await input.press("ArrowLeft");
      await input.press("ArrowLeft");
      await input.pressSequentially("X");
      await expectEditing("abcXde", 4);
      await input.press("Home");
      for (let i = 0; i < 3; i++) await input.press("Shift+ArrowRight");
      await cdp.send("Input.insertText", { text: "项目" });
      await expectEditing("项目Xde", 2);
      await input.press("Delete");
      await expectEditing("项目de", 2);
      return snapshot();
    });

    await run("whole text insertion preserves spaces, punctuation and emoji", async () => {
      await fresh();
      const text = "项目资料 Atlas / draft-2026，保留 空格 🙂";
      await cdp.send("Input.insertText", { text });
      await expectEditing(text);
      await input.press("ControlOrMeta+a");
      await cdp.send("Input.insertText", { text: "整段替换：项目文档 / abc 123" });
      await expectEditing("整段替换：项目文档 / abc 123");
      return { ...(await snapshot()), transport: "CDP bulk text insertion; system clipboard untouched" };
    });

    await run("theme, 360 width and sources preserve current query", async () => {
      await fresh();
      const query = "项目会议记录";
      await input.pressSequentially(query);
      await expectEditing(query);
      const theme = page.getByRole("radiogroup", { name: "主题", exact: true });
      await theme.getByRole("radio", { name: "浅色", exact: true }).click();
      await waitParam("theme", "light");
      await waitValue(query);
      await waitQuery(query);
      await page.getByRole("button", { name: "窄 360", exact: true }).click();
      await waitParam("width", "360");
      await waitValue(query);
      await waitQuery(query);
      const sourceGroup = page.getByRole("group", { name: "搜索来源", exact: true });
      assert(await sourceGroup.getByRole("button").count() === 3, "Unexpected search sources.");
      for (const [source, expected] of [["收藏", "favorite"], ["剪贴板", "clipboard"], ["全部", "favorite,clipboard"]]) {
        const button = sourceGroup.getByRole("button", { name: source, exact: true });
        await button.click();
        await page.waitForFunction((label) => {
          const group = document.querySelector('[role="group"][aria-label="搜索来源"]');
          return [...(group?.querySelectorAll("button") ?? [])]
            .some((element) => element.textContent === label && element.getAttribute("aria-pressed") === "true");
        }, source);
        await expectEditing(query);
        const rows = await stage.locator("[data-ceabox-source]").evaluateAll((elements) =>
          elements.map((element) => element.dataset.ceaboxSource));
        assert(rows.join(",") === expected, "Unexpected local results for " + source);
      }
      await theme.getByRole("radio", { name: "深色", exact: true }).click();
      await waitParam("theme", "dark");
      await waitValue(query);
      await waitQuery(query);
      return { value: await input.inputValue(), width: new URL(page.url()).searchParams.get("width") };
    });

    await run("uncommitted IME draft survives stage-only link", async () => {
      await fresh();
      const draft = "xiang";
      await composition(draft);
      await waitValue(draft);
      assert(routeQuery() === "", "Composition update persisted the draft before using a navigation control.");
      const link = page.getByRole("link", { name: "仅显示舞台", exact: true });
      await page.waitForFunction((expected) => [...document.querySelectorAll("a")].some((element) =>
        element.textContent === "仅显示舞台"
          && new URL(element.href).searchParams.get("query") === expected), draft);
      const href = new URL(await link.getAttribute("href"), page.url());
      assert(href.searchParams.get("query") === draft && href.searchParams.get("bare") === "1",
        "Stage-only link omitted the current IME draft.");
      await link.click();
      await waitParam("bare", "1");
      await waitValue(draft);
      await waitQuery(draft);
      await expectOpenWithoutExecution();
      return { draft, query: routeQuery(), bare: true };
    });

    await run("clear input and URL agree", async () => {
      await fresh("项目");
      await stage.getByRole("button", { name: "清空搜索", exact: true }).click();
      await expectEditing("");
      assert(!new URL(page.url()).searchParams.has("query"), "Clear left a stale query parameter.");
      return snapshot();
    });

    await run("browser POP restores query on back and forward", async () => {
      await fresh("项目文档");
      const next = new URL(page.url());
      next.searchParams.set("query", "会议记录");
      // Public browser-history setup only, without accessing React/router state.
      // The assertions use real Back/Forward POP events in this same document.
      await page.evaluate((url) => history.pushState(null, "", url), next.href);
      await page.goBack();
      await waitQuery("项目文档");
      await waitValue("项目文档");
      await page.goForward();
      await waitQuery("会议记录");
      await waitValue("会议记录");
      await input.fill("后退前的新查询");
      await expectEditing("后退前的新查询");
      await page.goBack();
      await waitQuery("项目文档");
      await waitValue("项目文档");
      return snapshot();
    });
  } finally {
    if (cdp) await cdp.detach();
  }

  return {
    ok: checks.every((check) => check.ok),
    passed: checks.filter((check) => check.ok).length,
    total: checks.length,
    checks,
    limitations: [
      "Chromium CDP composition covers browser input events, not a third-party desktop IME candidate window.",
      "Bulk insertion covers paste-like whole-text editing without touching the operating-system clipboard.",
    ],
  };
}
