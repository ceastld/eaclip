import { useMemo, useState } from "react";
import type { ClipHostDismissBehavior } from "../core/clipHostDismissBehavior";
import {
  DEFAULT_HOST_HIDE_SNAPSHOT,
  evaluateHostHidePolicy,
  type HostHideSnapshot,
  type HostHideTrigger
} from "../core/hostHidePolicy";
import {
  formatFakeFocus,
  formatKeyboard,
  formatWindowAction,
  HOST_HIDE_BEHAVIOR_OPTIONS,
  HOST_HIDE_POLICY_TREE,
  HOST_HIDE_SCENARIOS,
  HOST_HIDE_TRIGGER_OPTIONS,
  HOST_HIT_TEST_CASES,
  labelsForDecisionPath,
  nodeMatchesPath,
  nodePathIds,
  type HidePolicyTreeNode
} from "../core/hostHidePolicyTree";

type FlagKey = {
  key: keyof HostHideSnapshot;
  label: string;
  group: string;
};

const FLAG_TOGGLES: readonly FlagKey[] = [
  { key: "visible", label: "窗口可见", group: "窗口" },
  { key: "isPinned", label: "置顶", group: "窗口" },
  { key: "isCollapsed", label: "已折叠", group: "窗口" },
  { key: "isActive", label: "WPF 激活", group: "窗口" },
  { key: "moveInteractionActive", label: "拖动 / 改尺寸", group: "窗口" },
  { key: "spaModalOpen", label: "SPA 弹层", group: "窗口" },
  { key: "isLayoutBusy", label: "布局忙", group: "窗口" },
  { key: "pointerInHost", label: "指针在宿主", group: "参与" },
  { key: "hasFakeFocus", label: "假焦点", group: "参与" },
  { key: "ignorePointerUntilLeave", label: "忽略展开直到离开", group: "参与" },
  { key: "noFocusSessionActive", label: "无焦点会话", group: "无焦点" },
  { key: "enableNoFocusMode", label: "启用无焦点", group: "无焦点" },
  { key: "hasOpenHostOverlay", label: "宿主浮层", group: "无焦点" },
  { key: "foregroundIsHostRelated", label: "前台属宿主", group: "贴边" },
  { key: "canApplyEdgeTuck", label: "可贴边", group: "贴边" },
  { key: "stillVisibleAfterEdgeHide", label: "贴边后仍可见", group: "贴边" },
  { key: "webViewReady", label: "WebView 就绪", group: "键盘" },
  { key: "deferHostKeyboardRouting", label: "可编辑框接管", group: "键盘" },
  { key: "foregroundIsOwnedDialog", label: "自有对话框", group: "键盘" },
  { key: "modifierBlocking", label: "Ctrl/Alt/Win", group: "键盘" },
  { key: "isDigitKey", label: "数字键", group: "键盘" },
  { key: "isEscape", label: "Esc", group: "键盘" },
  { key: "isNavigationKey", label: "导航键", group: "键盘" }
];

const KIND_LABEL: Record<HidePolicyTreeNode["kind"], string> = {
  start: "起点",
  group: "分组",
  trigger: "触发",
  gate: "判断",
  mode: "模式",
  result: "结果"
};

function FlowNode({
  node,
  path,
  index,
  parentOnPath,
  showAll
}: {
  node: HidePolicyTreeNode;
  path: readonly string[];
  index: number;
  parentOnPath: boolean;
  showAll: boolean;
}): JSX.Element {
  const ids = nodePathIds(node);
  const passthrough = ids.length === 0;
  const selfMatch = !passthrough && index < path.length && ids.includes(path[index]);
  const childIndex = passthrough ? index : selfMatch ? index + 1 : -1;
  const onPath = passthrough ? nodeMatchesPath(node, path, index) : selfMatch;
  const isCurrent = selfMatch && index === path.length - 1;
  const dim = parentOnPath && !onPath;
  const showChildren = Boolean(node.children?.length) && (showAll || onPath || passthrough);

  return (
    <div
      className={[
        "hide-policy-flow-node",
        onPath ? "is-on-path" : "",
        dim ? "is-off-path" : "",
        isCurrent ? "is-current" : ""
      ]
        .filter(Boolean)
        .join(" ")}
    >
      <div
        className={[
          "hide-policy-flow-card",
          `is-kind-${node.kind}`,
          node.tone ? `is-tone-${node.tone}` : "",
          onPath ? "is-on-path" : "",
          isCurrent ? "is-current" : ""
        ]
          .filter(Boolean)
          .join(" ")}
      >
        {KIND_LABEL[node.kind] !== node.label ? (
          <span className="hide-policy-flow-kind">{KIND_LABEL[node.kind]}</span>
        ) : null}
        <span className="hide-policy-flow-label">{node.label}</span>
        {node.detail ? <span className="hide-policy-flow-detail">{node.detail}</span> : null}
      </div>
      {showChildren ? (
        <div className="hide-policy-flow-kids" role="group">
          {node.children?.map((child) => (
            <div key={child.key} className="hide-policy-flow-kid">
              <FlowNode
                node={child}
                path={path}
                index={childIndex < 0 ? path.length : childIndex}
                parentOnPath={onPath}
                showAll={showAll}
              />
            </div>
          ))}
        </div>
      ) : null}
    </div>
  );
}

export function HidePolicyDevPage(): JSX.Element {
  const [trigger, setTrigger] = useState<HostHideTrigger>("poll");
  const [snapshot, setSnapshot] = useState<HostHideSnapshot>(DEFAULT_HOST_HIDE_SNAPSHOT);
  const [activeScenario, setActiveScenario] = useState<string>("hide-poll");
  const [graceMs, setGraceMs] = useState(0);
  const [showAll, setShowAll] = useState(true);

  const liveSnapshot = useMemo(
    () => ({
      ...snapshot,
      expandGraceUntil: graceMs,
      noFocusShowGraceUntil: snapshot.noFocusShowGraceUntil > 0 ? snapshot.noFocusShowGraceUntil : graceMs
    }),
    [snapshot, graceMs]
  );

  const windowDecision = useMemo(
    () => evaluateHostHidePolicy(trigger, liveSnapshot, 0),
    [trigger, liveSnapshot]
  );
  const keyDecision = useMemo(() => evaluateHostHidePolicy("keyDown", liveSnapshot, 0), [liveSnapshot]);
  const pathLabels = useMemo(
    () => labelsForDecisionPath(windowDecision.path),
    [windowDecision.path]
  );

  const groups = useMemo(() => {
    const map = new Map<string, typeof HOST_HIDE_SCENARIOS>();
    for (const item of HOST_HIDE_SCENARIOS) {
      const list = map.get(item.group) ?? [];
      map.set(item.group, [...list, item]);
    }
    return [...map.entries()];
  }, []);

  const applyScenario = (id: string): void => {
    const item = HOST_HIDE_SCENARIOS.find((s) => s.id === id);
    if (!item) {
      return;
    }
    setActiveScenario(id);
    setTrigger(item.trigger);
    setSnapshot(item.snapshot);
    setGraceMs(Math.max(item.snapshot.expandGraceUntil, item.snapshot.noFocusShowGraceUntil));
  };

  const setBehavior = (behavior: ClipHostDismissBehavior): void => {
    setActiveScenario("");
    setSnapshot((prev) => ({ ...prev, behavior }));
  };

  const setFlag = (key: keyof HostHideSnapshot, value: boolean): void => {
    setActiveScenario("");
    setSnapshot((prev) => ({ ...prev, [key]: value }));
  };

  const flagGroups = useMemo(() => {
    const map = new Map<string, FlagKey[]>();
    for (const flag of FLAG_TOGGLES) {
      const list = map.get(flag.group) ?? [];
      map.set(flag.group, [...list, flag]);
    }
    return [...map.entries()];
  }, []);

  return (
    <div className="hide-policy-page">
      <header className="hide-policy-head">
        <div className="hide-policy-head-copy">
          <h1 className="hide-policy-title">隐藏与假焦点决策树</h1>
          <p className="hide-policy-desc">
            与 <code>HostHidePolicy</code> 同一棵树。亮色是当前输入走的分支，灰色是其它情况。
          </p>
        </div>
        <div className="hide-policy-results" aria-live="polite">
          <article className={`hide-policy-result is-${windowDecision.windowAction}`}>
            <div className="hide-policy-result-kicker">窗口</div>
            <div className="hide-policy-result-value">{formatWindowAction(windowDecision.windowAction)}</div>
          </article>
          <article className={`hide-policy-result is-ff-${windowDecision.fakeFocusAction}`}>
            <div className="hide-policy-result-kicker">假焦点</div>
            <div className="hide-policy-result-value">{formatFakeFocus(windowDecision.fakeFocusAction)}</div>
          </article>
          <article className={`hide-policy-result is-key-${keyDecision.keyboardRouting}`}>
            <div className="hide-policy-result-kicker">此时按键</div>
            <div className="hide-policy-result-value">{formatKeyboard(keyDecision.keyboardRouting)}</div>
          </article>
          <article className="hide-policy-result">
            <div className="hide-policy-result-kicker">点窗外钩</div>
            <div className="hide-policy-result-value">
              {windowDecision.listenForOutsideClick ? "监听" : "不装钩"}
            </div>
          </article>
        </div>
        <p className="hide-policy-reason">{windowDecision.reason}</p>
        <ol className="hide-policy-path-pills" aria-label="当前路径">
          {pathLabels.map((label, i) => (
            <li key={`${label}-${i}`}>
              {i > 0 ? <span className="hide-policy-path-arrow" aria-hidden="true" /> : null}
              <span>{label}</span>
            </li>
          ))}
        </ol>
        {windowDecision.nextIgnorePointerUntilLeave ? (
          <p className="hide-policy-ignore">下一步：忽略指针展开，直到指针真正离开一次。</p>
        ) : null}
        <label className="hide-policy-show-all">
          <input type="checkbox" checked={showAll} onChange={(e) => setShowAll(e.target.checked)} />
          展开整棵树（关掉则只展开当前路径）
        </label>
      </header>

      <div className="hide-policy-body">
        <section className="hide-policy-canvas" aria-label="决策树">
          <div className="hide-policy-flow">
            <FlowNode
              node={HOST_HIDE_POLICY_TREE}
              path={windowDecision.path}
              index={0}
              parentOnPath
              showAll={showAll}
            />
          </div>
        </section>

        <aside className="hide-policy-rail" aria-label="场景与输入">
          <div className="hide-policy-controls">
            <label>
              触发
              <select value={trigger} onChange={(e) => setTrigger(e.target.value as HostHideTrigger)}>
                {HOST_HIDE_TRIGGER_OPTIONS.map((opt) => (
                  <option key={opt.value} value={opt.value}>
                    {opt.label}
                  </option>
                ))}
              </select>
            </label>
            <label>
              消失方式
              <select
                value={snapshot.behavior}
                onChange={(e) => setBehavior(e.target.value as ClipHostDismissBehavior)}
              >
                {HOST_HIDE_BEHAVIOR_OPTIONS.map((opt) => (
                  <option key={opt.value} value={opt.value}>
                    {opt.label}
                  </option>
                ))}
              </select>
            </label>
            <label>
              展开宽限 (ms)
              <input
                type="number"
                min={0}
                max={2000}
                step={100}
                value={graceMs}
                onChange={(e) => {
                  setActiveScenario("");
                  setGraceMs(Number(e.target.value) || 0);
                }}
              />
            </label>
          </div>

          {groups.map(([group, items]) => (
            <section key={group} className="hide-policy-scenario-group">
              <h2>{group}</h2>
              <ul>
                {items.map((item) => (
                  <li key={item.id}>
                    <button
                      type="button"
                      className={item.id === activeScenario ? "is-active" : ""}
                      onClick={() => applyScenario(item.id)}
                    >
                      {item.title}
                    </button>
                  </li>
                ))}
              </ul>
            </section>
          ))}

          {flagGroups.map(([group, flags]) => (
            <fieldset key={group} className="hide-policy-flags">
              <legend>{group}</legend>
              {flags.map((flag) => (
                <label key={flag.key}>
                  <input
                    type="checkbox"
                    checked={Boolean(liveSnapshot[flag.key])}
                    onChange={(e) => setFlag(flag.key, e.target.checked)}
                  />
                  {flag.label}
                </label>
              ))}
            </fieldset>
          ))}

          <section className="hide-policy-hit" aria-label="命中测试">
            <h2>点是否在宿主上</h2>
            <ul>
              {HOST_HIT_TEST_CASES.map((item) => (
                <li key={item.id}>
                  <strong>{item.inside ? "窗内" : "窗外"}</strong>
                  <span>{item.title}</span>
                </li>
              ))}
            </ul>
          </section>
        </aside>
      </div>
    </div>
  );
}
