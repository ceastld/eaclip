import { lazy, Suspense, useCallback, useEffect, useState } from "react";
import { executeClipHostVerb } from "../core/clipHostVerbClient";
import { postMainHostCommand } from "../core/mainHostChrome";
import { copyLatestClipHostLog } from "../core/copyLatestClipHostLog";
import { subscribeClipHostWindowState } from "../core/clipHostWindowBridge";

const MainHostHomeGlobalSettings = lazy(() =>
  import("./MainHostHomeGlobalSettings").then((module) => ({ default: module.MainHostHomeGlobalSettings }))
);

type MainHostRpcSnapshot = {
  quickerRpcStatusText: string;
  verbRpcStatusText: string;
  closeBehavior: "MinimizeToTray" | "ExitApplication" | string;
  showTrayIcon: boolean;
};

const DEFAULT_RPC: MainHostRpcSnapshot = {
  quickerRpcStatusText: "未连接",
  verbRpcStatusText: "未就绪",
  closeBehavior: "MinimizeToTray",
  showTrayIcon: true
};

const PRIMARY_ACTIONS = [
  { label: "剪贴板", command: "openClipboard" as const },
  { label: "超级面板", command: "openPanel" as const },
  { label: "超级菜单", command: "openMenu" as const, menu: "super" as const },
  { label: "书签", command: "openMenu" as const, menu: "bookmarks" as const }
];

const MENU_ACTIONS = [
  { label: "文件", menu: "file" as const },
  { label: "窗口", menu: "window" as const },
  { label: "文本", menu: "text" as const },
  { label: "收藏", menu: "favor" as const },
  { label: "剪贴板", menu: "clipboard" as const }
];

function openHostMenu(menu: string): void {
  void executeClipHostVerb(`menu ${menu}`);
}

function rpcStatusTone(text: string): "ok" | "warn" | "muted" {
  const normalized = text.trim().toLowerCase();
  if (!normalized || normalized.includes("未") || normalized.includes("失败") || normalized.includes("断开")) {
    return "warn";
  }
  if (normalized.includes("连接") || normalized.includes("就绪") || normalized.includes("正常") || normalized === "处理中") {
    return "ok";
  }
  return "muted";
}

export function MainHomePage(): JSX.Element {
  const [rpc, setRpc] = useState<MainHostRpcSnapshot>(DEFAULT_RPC);
  const [logCopied, setLogCopied] = useState(false);
  const [logCopyError, setLogCopyError] = useState("");
  const [showGlobalSettings, setShowGlobalSettings] = useState(false);

  useEffect(
    () =>
      subscribeClipHostWindowState((detail) => {
        if (detail.host !== "main") {
          return;
        }

        const extended = detail as typeof detail & {
          quickerRpcConnected?: boolean;
          verbRpcListenerReady?: boolean;
          verbRpcClientConnected?: boolean;
          quickerRpcStatusText?: string;
          verbRpcStatusText?: string;
          closeBehavior?: string;
          showTrayIcon?: boolean;
        };

        setRpc({
          // Status flags carry the state; Rust's legacy text can be a long
          // diagnostic hint, which must not become a right-aligned status label.
          quickerRpcStatusText: extended.quickerRpcConnected === true ? "已连接" : "未连接",
          verbRpcStatusText: extended.verbRpcListenerReady === true
            ? (extended.verbRpcClientConnected === true ? "处理中" : "已就绪")
            : "未就绪",
          closeBehavior: extended.closeBehavior ?? DEFAULT_RPC.closeBehavior,
          showTrayIcon: extended.showTrayIcon ?? DEFAULT_RPC.showTrayIcon
        });
      }),
    []
  );

  useEffect(() => {
    if (typeof window.requestIdleCallback === "function") {
      const idleId = window.requestIdleCallback(() => setShowGlobalSettings(true), { timeout: 500 });
      return () => window.cancelIdleCallback(idleId);
    }

    const timer = window.setTimeout(() => setShowGlobalSettings(true), 80);
    return () => window.clearTimeout(timer);
  }, []);

  const onCloseBehaviorChange = useCallback((behavior: "minimizeToTray" | "exitApplication") => {
    postMainHostCommand("setCloseBehavior", { behavior });
    setRpc((prev) => ({
      ...prev,
      closeBehavior: behavior === "exitApplication" ? "ExitApplication" : "MinimizeToTray"
    }));
  }, []);

  const onShowTrayIconChange = useCallback((show: boolean) => {
    postMainHostCommand("setShowTrayIcon", { show });
    setRpc((prev) => ({
      ...prev,
      showTrayIcon: show
    }));
  }, []);

  const closeToTray = rpc.closeBehavior !== "ExitApplication";
  const minimizeLabel = rpc.showTrayIcon ? "缩小到托盘" : "关闭后在后台运行";

  const onCopyLatestLog = useCallback(() => {
    void (async () => {
      setLogCopyError("");
      const result = await copyLatestClipHostLog();
      if (result.ok) {
        setLogCopied(true);
        window.setTimeout(() => setLogCopied(false), 1600);
        return;
      }

      setLogCopyError(result.error);
    })();
  }, []);

  return (
    <div className="main-home-page">
      <header className="main-home-header">
        <h1 className="main-home-header-title">首页</h1>
        <p className="main-home-header-desc">快捷打开剪贴板、超级面板与各类超级菜单</p>
      </header>

      <section className="main-home-section" aria-label="打开">
        <div className="main-home-open-primary">
          {PRIMARY_ACTIONS.map((action) => (
            <button
              key={action.label}
              type="button"
              className="main-home-open-btn main-home-open-btn--accent"
              onClick={() =>
                action.command === "openMenu"
                  ? openHostMenu(action.menu)
                  : postMainHostCommand(action.command)
              }
            >
              {action.label}
            </button>
          ))}
        </div>
        <div className="main-home-open-menus">
          <span className="main-home-open-menus-label">菜单</span>
          <div className="main-home-open-menus-list">
            {MENU_ACTIONS.map((action) => (
              <button
                key={action.menu}
                type="button"
                className="main-home-open-btn main-home-open-btn--ghost"
                onClick={() => openHostMenu(action.menu)}
              >
                {action.label}
              </button>
            ))}
          </div>
        </div>
      </section>

      <section className="main-home-section main-home-meta-row" aria-label="状态与系统">
        <div className="main-home-meta-col">
          <h2 className="main-home-meta-label">Quicker 连接</h2>
          <dl className="main-home-status-compact">
            <div className="main-home-status-row">
              <dt>Quicker → ClipHost</dt>
              <dd className={`main-home-status-value is-${rpcStatusTone(rpc.verbRpcStatusText)}`}>
                {rpc.verbRpcStatusText}
              </dd>
            </div>
            <div className="main-home-status-row">
              <dt>ClipHost → Quicker</dt>
              <dd className={`main-home-status-value is-${rpcStatusTone(rpc.quickerRpcStatusText)}`}>
                {rpc.quickerRpcStatusText}
              </dd>
            </div>
          </dl>
          {rpc.quickerRpcStatusText === "未连接" ? (
            <p className="main-home-connection-hint">在 Quicker 中启动 IntelliTools。</p>
          ) : null}
        </div>

        <div className="main-home-meta-col">
          <h2 className="main-home-meta-label">窗口行为</h2>
          <div className="main-home-close-inline">
            <label className="main-home-close-option">
              <input
                type="checkbox"
                checked={rpc.showTrayIcon}
                onChange={(e) => onShowTrayIconChange(e.target.checked)}
              />
              <span>显示托盘图标</span>
            </label>
            <label className="main-home-close-option">
              <input
                type="radio"
                name="main-close-behavior"
                checked={closeToTray}
                onChange={() => onCloseBehaviorChange("minimizeToTray")}
              />
              <span>{minimizeLabel}</span>
            </label>
            <label className="main-home-close-option">
              <input
                type="radio"
                name="main-close-behavior"
                checked={!closeToTray}
                onChange={() => onCloseBehaviorChange("exitApplication")}
              />
              <span>退出程序</span>
            </label>
          </div>
        </div>

        <div className="main-home-meta-col main-home-meta-col--system">
          <h2 className="main-home-meta-label">系统操作</h2>
          <div className="main-home-sys-actions">
            <button
              type="button"
              className="main-home-open-btn main-home-open-btn--ghost"
              onClick={() => postMainHostCommand("openLog")}
            >
              查看日志
            </button>
            <button
              type="button"
              className="main-home-open-btn main-home-open-btn--ghost"
              onClick={onCopyLatestLog}
              aria-label={logCopied ? "已复制最新日志" : "复制最新日志"}
              title={logCopyError || undefined}
            >
              {logCopied ? "已复制" : "复制日志"}
            </button>
            <button
              type="button"
              className="main-home-open-btn main-home-open-btn--ghost"
              onClick={() => postMainHostCommand("restart")}
            >
              重启
            </button>
            <button
              type="button"
              className="main-home-open-btn main-home-open-btn--ghost main-home-open-btn--danger"
              onClick={() => postMainHostCommand("exit")}
            >
              退出
            </button>
          </div>
        </div>
      </section>

      {showGlobalSettings ? (
        <Suspense
          fallback={
            <section className="main-home-section main-home-settings-embed" aria-label="系统设置">
              <p className="main-home-settings-embed-loading">正在加载…</p>
            </section>
          }
        >
          <MainHostHomeGlobalSettings />
        </Suspense>
      ) : (
        <section className="main-home-section main-home-settings-embed" aria-label="系统设置">
          <p className="main-home-settings-embed-loading">正在加载…</p>
        </section>
      )}
    </div>
  );
}
