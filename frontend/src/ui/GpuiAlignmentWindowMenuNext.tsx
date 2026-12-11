import { useEffect, useRef, useState, type KeyboardEvent, type MutableRefObject, type ReactNode } from "react";
import { NextIcon } from "./GpuiAlignmentNextStage";
import "./GpuiAlignmentWindowMenuNext.css";

// Window category redesign proposal (2026-10-23). Keeps the confirmed mapping —
// left click switches, hover shows actions, right click shows information — and
// only refines the cascade: real app icons with plain titles, state chips instead
// of 【前台】 prefixes, a header naming the target window, and an opt-in small
// thumbnail (off by default; Alt+Tab already offers large previews). Fixed
// samples only: no HWND, DWM thumbnail, focus or process is touched. Fields match
// `window_menu::WindowInfo` and the commands in `menu_api::window_ops` /
// `window_context_from_info`.

type AppKey = "code" | "edge" | "explorer" | "terminal" | "wecom" | "photos" | "notepad";
type App = { name: string; process: string; path: string; className: string; icon: string };

function svg(body: string, w = 32, h = 32): string {
  return `data:image/svg+xml;utf8,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}">${body}</svg>`)}`;
}
const APPS: Record<AppKey, App> = {
  code: { name: "Visual Studio Code", process: "Code.exe", path: "C:\\Program Files\\Microsoft VS Code\\Code.exe", className: "Chrome_WidgetWin_1",
    icon: svg(`<path d="M23 3l6 3v20l-6 3L10 17l-5 4-3-1.5v-7L5 11l5 4z" fill="#1f8ad2"/><path d="M23 3v26L10 17z" fill="#3ba1e8"/><path d="M5 11l18 18V3L5 21z" fill="none"/>`) },
  edge: { name: "Microsoft Edge", process: "msedge.exe", path: "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe", className: "Chrome_WidgetWin_1",
    icon: svg(`<defs><linearGradient id="e" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#36c3a3"/><stop offset="1" stop-color="#1167c9"/></linearGradient></defs><circle cx="16" cy="16" r="13" fill="url(#e)"/><path d="M9 18c0-5 4-8 9-8 4 0 7 2 7 5 0 2-2 3-4 3h-7c0 3 3 5 7 5 2 0 4-1 5-2-2 3-5 5-9 5-5 0-8-4-8-8z" fill="#fff" opacity=".9"/>`) },
  explorer: { name: "文件资源管理器", process: "explorer.exe", path: "C:\\Windows\\explorer.exe", className: "CabinetWClass",
    icon: svg(`<path d="M3 8a2 2 0 012-2h7l3 3h12a2 2 0 012 2v14a2 2 0 01-2 2H5a2 2 0 01-2-2z" fill="#e8a317"/><path d="M3 13h26v12a2 2 0 01-2 2H5a2 2 0 01-2-2z" fill="#f8c63d"/>`) },
  terminal: { name: "终端", process: "WindowsTerminal.exe", path: "C:\\Program Files\\WindowsApps\\Microsoft.WindowsTerminal\\WindowsTerminal.exe", className: "CASCADIA_HOSTING_WINDOW_CLASS",
    icon: svg(`<rect x="3" y="5" width="26" height="22" rx="3" fill="#2b2f3a"/><rect x="3" y="5" width="26" height="5" rx="2" fill="#454b5c"/><path d="M8 15l4 3-4 3" stroke="#e6e6e6" stroke-width="2" fill="none" stroke-linecap="round"/><path d="M14 22h8" stroke="#e6e6e6" stroke-width="2" stroke-linecap="round"/>`) },
  wecom: { name: "企业微信", process: "WXWork.exe", path: "C:\\Program Files (x86)\\WXWork\\WXWork.exe", className: "WeWorkWindow",
    icon: svg(`<rect x="3" y="3" width="26" height="26" rx="7" fill="#2c7cf6"/><ellipse cx="14" cy="15" rx="7" ry="6" fill="#fff"/><ellipse cx="19.5" cy="18.5" rx="5" ry="4.2" fill="#d9e8ff"/>`) },
  photos: { name: "照片", process: "Photos.exe", path: "C:\\Program Files\\WindowsApps\\Microsoft.Windows.Photos\\Photos.exe", className: "WinUIDesktopWin32WindowClass",
    icon: svg(`<rect x="3" y="5" width="26" height="22" rx="4" fill="#3a7bd5"/><circle cx="11" cy="12" r="3" fill="#ffd35c"/><path d="M3 23l8-7 6 5 4-3 8 6v1a2 2 0 01-2 2H5a2 2 0 01-2-2z" fill="#9bd3ff"/>`) },
  notepad: { name: "记事本", process: "Notepad.exe", path: "C:\\Windows\\System32\\Notepad.exe", className: "Notepad",
    icon: svg(`<rect x="6" y="3" width="20" height="26" rx="3" fill="#e9f1fb"/><rect x="6" y="3" width="20" height="6" rx="2" fill="#4f8fd8"/><path d="M10 14h12M10 18h12M10 22h8" stroke="#7a8696" stroke-width="1.6" stroke-linecap="round"/>`) }
};

type WinSample = {
  id: string;
  app: AppKey;
  title: string;
  handle: string;
  pid: number;
  foreground?: boolean;
  topmost?: boolean;
  minimized?: boolean;
  maximized?: boolean;
  penetrate?: boolean;
  opacity: number;
  rect: [number, number, number, number];
};

// Z-order, like `EnumWindows`; the trigger window is the foreground one.
const SAMPLES: WinSample[] = [
  { id: "w1", app: "code", title: "super_menu.rs — clip — Visual Studio Code", handle: "0x000A032E", pid: 4208, foreground: true, opacity: 100, rect: [144, 96, 1480, 920] },
  { id: "w2", app: "edge", title: "Window Switcher 交互参考 - Microsoft Edge", handle: "0x000C057A", pid: 7360, maximized: true, opacity: 100, rect: [0, 0, 2560, 1392] },
  { id: "w3", app: "code", title: "DESIGN.md — clip — Visual Studio Code", handle: "0x000B0442", pid: 4208, topmost: true, opacity: 85, rect: [1320, 140, 1100, 860] },
  { id: "w4", app: "explorer", title: "C:\\Projects\\eaclip", handle: "0x000F024C", pid: 5680, opacity: 100, rect: [320, 220, 1020, 680] },
  { id: "w5", app: "terminal", title: "pwsh — dev-cliphost-gpui.ps1", handle: "0x00120A10", pid: 9012, opacity: 100, rect: [600, 500, 1100, 640] },
  { id: "w6", app: "edge", title: "GPUI 文档 · Window - Microsoft Edge", handle: "0x000C0620", pid: 7360, opacity: 100, rect: [200, 120, 1600, 1000] },
  { id: "w7", app: "wecom", title: "企业微信", handle: "0x00140C22", pid: 6104, minimized: true, opacity: 100, rect: [-32000, -32000, 160, 28] },
  { id: "w8", app: "explorer", title: "下载", handle: "0x000F0A88", pid: 5680, opacity: 100, rect: [480, 300, 980, 640] },
  { id: "w9", app: "photos", title: "界面草图.png ‎- 照片", handle: "0x000D0638", pid: 9824, opacity: 75, penetrate: true, rect: [900, 260, 1200, 820] },
  { id: "w10", app: "notepad", title: "待办事项.txt - 记事本", handle: "0x000E029A", pid: 11640, minimized: true, opacity: 100, rect: [-32000, -32000, 160, 28] }
];

/** Mock DWM thumbnail; minimized windows have no live content, like the real API. */
function thumbnail(sample: WinSample): string {
  const bar = { code: "#1f2430", edge: "#f3f3f3", explorer: "#f7f7f7", terminal: "#0c0c0c", wecom: "#f5f6f7", photos: "#202020", notepad: "#ffffff" }[sample.app];
  const dark = sample.app === "code" || sample.app === "terminal" || sample.app === "photos";
  const fg = dark ? "#3a4152" : "#dfe3ea";
  const lines = (x: number, y: number, n: number, w: number) => Array.from({ length: n }, (_, i) => `<rect x="${x}" y="${y + i * 22}" width="${w - (i * 37) % 120}" height="9" rx="4" fill="${fg}"/>`).join("");
  const body = {
    code: `<rect y="28" width="44" height="292" fill="#181c25"/><rect x="44" y="28" width="120" height="292" fill="#1c212b"/>${lines(60, 50, 10, 90)}${lines(184, 50, 12, 320)}<rect x="184" y="72" width="90" height="9" rx="4" fill="#4fa3ff"/>`,
    edge: `<rect x="12" y="34" width="536" height="22" rx="11" fill="#e4e7ec"/><rect x="40" y="80" width="300" height="20" rx="5" fill="#2c7cf6" opacity=".85"/>${lines(40, 120, 7, 460)}<rect x="380" y="80" width="140" height="120" rx="8" fill="#d8e6fb"/>`,
    explorer: `<rect y="28" width="130" height="292" fill="#eef1f5"/>${lines(16, 50, 8, 90)}${Array.from({ length: 8 }, (_, i) => `<rect x="${152 + (i % 4) * 98}" y="${60 + Math.floor(i / 4) * 96}" width="62" height="48" rx="5" fill="#f8c63d"/><rect x="${152 + (i % 4) * 98}" y="${116 + Math.floor(i / 4) * 96}" width="62" height="8" rx="4" fill="#dfe3ea"/>`).join("")}`,
    terminal: `${lines(16, 48, 10, 380).split(fg).join("#2f3b2f")}<rect x="16" y="48" width="160" height="9" rx="4" fill="#6fd27a"/><rect x="16" y="268" width="12" height="14" fill="#e6e6e6"/>`,
    wecom: "",
    photos: `<rect x="60" y="44" width="440" height="250" rx="4" fill="#2c3340"/><rect x="90" y="70" width="180" height="200" rx="8" fill="#3a7bd5"/><rect x="290" y="70" width="180" height="90" rx="8" fill="#5d6b80"/><rect x="290" y="180" width="180" height="90" rx="8" fill="#5d6b80"/>`,
    notepad: `${lines(16, 48, 9, 420)}`
  }[sample.app];
  return svg(`<rect width="560" height="320" fill="${dark ? "#1b1f27" : "#ffffff"}"/><rect width="560" height="28" fill="${bar}"/><circle cx="530" cy="14" r="4" fill="${dark ? "#555" : "#bbb"}"/>${body}`, 560, 320);
}

type Level = { kind: "group"; app: AppKey; top: number } | { kind: "ops" | "info"; id: string; top: number; depth: 1 | 2 };
type Entry = { kind: "window"; win: WinSample } | { kind: "group"; app: AppKey; wins: WinSample[] };

const LIST_WIDTH = 340;
const OPS_WIDTH = 288;
const INFO_WIDTH = 324;
const MENU_TOP = 116;
const HOVER_SWITCH_MS = 90;
const CLOSE_GRACE_MS = 260;

function Glyph({ name }: { name: "min" | "max" | "restore" | "center" | "opacity" | "penetrate" | "kill" | "check" | "copy" | "window" }): JSX.Element {
  const path = {
    min: <path d="M3 8h10" />,
    max: <rect x="3.5" y="3.5" width="9" height="9" rx="1" />,
    restore: <><rect x="3.5" y="5.5" width="7" height="7" rx="1" /><path d="M6 3.5h5.5a1 1 0 011 1V10" /></>,
    center: <><rect x="2.5" y="2.5" width="11" height="11" rx="1.5" /><rect x="5.5" y="5.5" width="5" height="5" rx=".5" /></>,
    opacity: <><circle cx="8" cy="8" r="5.5" /><path d="M8 2.5a5.5 5.5 0 010 11z" fill="currentColor" /></>,
    penetrate: <><path d="M4 3l7 4.5-3 .8L9.5 12 8 12.7 6.5 9.2 4.5 11z" /><path d="M11.5 11.5l2 2" strokeDasharray="1.2 1.4" /></>,
    kill: <><circle cx="8" cy="8" r="5.5" /><path d="M5.8 5.8l4.4 4.4M10.2 5.8l-4.4 4.4" /></>,
    check: <path d="M3.5 8.5l3 3 6-7" />,
    copy: <><rect x="5.5" y="5.5" width="7.5" height="7.5" rx="1.2" /><path d="M3 10.5V4a1 1 0 011-1h6.5" /></>,
    window: <><rect x="2.5" y="3" width="11" height="10" rx="1.5" /><path d="M2.5 6h11" /></>
  }[name];
  return <svg className="wn-glyph" width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round" aria-hidden>{path}</svg>;
}

function AppIcon({ app, size = 18, dim }: { app: AppKey; size?: number; dim?: boolean }): JSX.Element {
  return <img className={`wn-app-icon${dim ? " is-dim" : ""}`} src={APPS[app].icon} width={size} height={size} alt="" draggable={false} />;
}

export function GpuiAlignmentWindowMenuNext({ grouping, preview, menuFont = 12, menuWidth = LIST_WIDTH, onNotice, onDismiss, keyHandler, stageSize }: {
  grouping: boolean;
  preview: boolean;
  /** Live `MenuFontSize` / `MenuMaxWidth` from the in-menu settings panel. */
  menuFont?: number;
  menuWidth?: number;
  onNotice: (message: string) => void;
  onDismiss: () => void;
  keyHandler: MutableRefObject<((event: KeyboardEvent<HTMLElement>) => boolean) | null>;
  stageSize: { width: number; height: number };
}): JSX.Element {
  const [wins, setWins] = useState(() => SAMPLES.map((sample) => ({ ...sample })));
  const [levels, setLevels] = useState<Level[]>([]);
  const [confirm, setConfirm] = useState<{ win: WinSample; all: boolean } | null>(null);
  const [thumbReady, setThumbReady] = useState<string | null>(null);
  const layerRef = useRef<HTMLDivElement>(null);
  const closeTimer = useRef<ReturnType<typeof setTimeout>>();
  const hoverTimer = useRef<ReturnType<typeof setTimeout>>();
  const pendingFocus = useRef<string | null>(null);

  const entries: Entry[] = grouping ? groupEntries(wins) : wins.map((win) => ({ kind: "window", win }));
  const byId = (id: string) => wins.find((win) => win.id === id);
  const opsLevel = levels.find((level): level is Extract<Level, { kind: "ops" | "info" }> => level.kind !== "group");
  const opsTarget = opsLevel ? byId(opsLevel.id) : undefined;

  useEffect(() => () => { clearTimeout(closeTimer.current); clearTimeout(hoverTimer.current); }, []);
  useEffect(() => { setLevels([]); }, [grouping]);
  // Thumbnails arrive asynchronously in the real host; show a short skeleton.
  useEffect(() => {
    if (!preview || !opsTarget) return;
    setThumbReady(null);
    const timer = setTimeout(() => setThumbReady(opsTarget.id), 180);
    return () => clearTimeout(timer);
  }, [preview, opsTarget?.id]);
  useEffect(() => {
    const selector = pendingFocus.current;
    if (!selector) return;
    pendingFocus.current = null;
    layerRef.current?.querySelector<HTMLElement>(selector)?.focus({ preventScroll: true });
  });

  useEffect(() => {
    keyHandler.current = (event) => {
      if (confirm) {
        if (event.key === "Escape") { setConfirm(null); return true; }
        return false;
      }
      const target = event.target instanceof HTMLElement ? event.target.closest<HTMLElement>("[data-wn-item]") : null;
      const menu = target?.closest<HTMLElement>("[data-wn-menu]");
      const depth = menu ? Number(menu.dataset.wnMenu) : -1;
      if (event.key === "Escape") {
        if (!levels.length) return false;
        pendingFocus.current = openerSelector(levels.length - 1);
        setLevels((old) => old.slice(0, -1));
        return true;
      }
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        const scope = menu ?? layerRef.current?.querySelector<HTMLElement>('[data-wn-menu="0"]');
        const items = Array.from(scope?.querySelectorAll<HTMLElement>("[data-wn-item]:not(:disabled)") ?? []);
        if (!items.length) return true;
        const index = target ? items.indexOf(target) : -1;
        const next = index < 0 ? (event.key === "ArrowDown" ? 0 : items.length - 1) : (index + (event.key === "ArrowDown" ? 1 : -1) + items.length) % items.length;
        items[next].focus({ preventScroll: true });
        items[next].scrollIntoView({ block: "nearest" });
        if (depth >= 0) setLevels((old) => old.slice(0, depth));
        return true;
      }
      if (!target) return false;
      if (event.key === "ArrowRight" && target.dataset.wnExpand) {
        target.dispatchEvent(new CustomEvent("wn-expand", { bubbles: false }));
        pendingFocus.current = `[data-wn-menu="${depth + 1}"] [data-wn-item]`;
        return true;
      }
      if (event.key === "ArrowLeft" && depth > 0) {
        pendingFocus.current = openerSelector(depth - 1);
        setLevels((old) => old.slice(0, depth - 1));
        return true;
      }
      if ((event.key === "ContextMenu" || (event.key === "F10" && event.shiftKey)) && target.dataset.wnWindow) {
        target.dispatchEvent(new CustomEvent("wn-info", { bubbles: false }));
        pendingFocus.current = `[data-wn-menu="${depth + 1}"] [data-wn-item]`;
        return true;
      }
      if ((event.key === "Enter" || event.key === " ") && !event.repeat) { target.click(); return true; }
      return false;
    };
    return () => { keyHandler.current = null; };
  });

  /** The row in menu `depth` that opened `levels[depth]`, so ← / Esc return focus to it. */
  function openerSelector(depth: number): string {
    const level = levels[depth];
    const row = level.kind === "group" ? `[data-wn-group="${level.app}"]` : `[data-wn-window="${level.id}"]`;
    return `[data-wn-menu="${depth}"] ${row}`;
  }
  function cancelClose(): void { clearTimeout(closeTimer.current); }
  function scheduleClose(): void { cancelClose(); clearTimeout(hoverTimer.current); closeTimer.current = setTimeout(() => setLevels([]), CLOSE_GRACE_MS); }
  function rowTop(element: HTMLElement): number {
    const layer = layerRef.current?.getBoundingClientRect();
    return layer ? element.getBoundingClientRect().top - layer.top - 5 : MENU_TOP;
  }
  /** Opens `level` at `depth`; hover waits briefly when replacing an open submenu so diagonal moves don't flip it. */
  function open(depth: number, level: Level, fromHover: boolean): void {
    cancelClose();
    clearTimeout(hoverTimer.current);
    const apply = () => setLevels((old) => {
      const same = old[depth];
      if (fromHover && same && same.kind === level.kind && ("id" in same ? same.id === (level as { id: string }).id : same.app === (level as { app: AppKey }).app)) return old;
      // Hover never replaces a right-click info menu of the same window.
      if (fromHover && same?.kind === "info" && level.kind === "ops" && same.id === level.id) return old;
      return [...old.slice(0, depth), level];
    });
    if (fromHover && levels.length > depth) hoverTimer.current = setTimeout(apply, HOVER_SWITCH_MS);
    else apply();
  }
  function activate(win: WinSample): void {
    onNotice(`预览：切换到「${win.title}」并收起菜单`);
    onDismiss();
  }
  function patch(win: WinSample, change: Partial<WinSample>, message: string): void {
    setWins((old) => old.map((item) => item.id === win.id ? { ...item, ...change } : item));
    onNotice(`预览：${message} · ${APPS[win.app].name}`);
  }
  function removeWindows(predicate: (win: WinSample) => boolean, message: string): void {
    setWins((old) => old.filter((win) => !predicate(win)));
    setLevels([]);
    onNotice(`预览：${message}`);
  }

  function windowRow(win: WinSample, depth: number): JSX.Element {
    const app = APPS[win.app];
    const openLevel = levels[depth];
    const isOpen = openLevel && openLevel.kind !== "group" && openLevel.id === win.id;
    return <button type="button" role="menuitem" key={win.id} data-wn-item data-wn-window={win.id} data-wn-expand="ops" data-wn-open={isOpen ? "true" : undefined}
      className={`wn-row${isOpen ? " is-open" : ""}${win.minimized ? " is-minimized" : ""}`} aria-haspopup="menu" aria-expanded={Boolean(isOpen)}
      title={`${win.title}\n${app.name} · ${app.process}`} aria-label={`切换到 ${win.title}`}
      ref={(element) => bindRowEvents(element, depth, win)}
      onPointerEnter={(event) => open(depth, { kind: "ops", id: win.id, top: rowTop(event.currentTarget), depth: depth as 1 | 2 }, true)}
      onMouseDown={(event) => event.preventDefault()} onClick={(event) => { if (event.detail <= 1) activate(win); }}
      onContextMenu={(event) => { event.preventDefault(); open(depth, { kind: "info", id: win.id, top: rowTop(event.currentTarget), depth: depth as 1 | 2 }, false); }}>
      <AppIcon app={win.app} dim={win.minimized} />
      <span className="wn-row-title">{win.title}</span>
      <span className="wn-badges">
        {win.foreground && <span className="wn-chip is-accent">前台</span>}
        {win.minimized && <span className="wn-chip">最小化</span>}
        {win.opacity < 100 && <span className="wn-chip" title="不透明度">{win.opacity}%</span>}
        {win.penetrate && <span className="wn-chip" title="鼠标穿透">穿透</span>}
        {win.topmost && <span className="wn-pin" title="已置顶"><NextIcon name="pin" size={12} /></span>}
      </span>
      <span className="wn-chevron" aria-hidden onClick={(event) => { event.stopPropagation(); open(depth, { kind: "ops", id: win.id, top: rowTop(event.currentTarget.parentElement!), depth: depth as 1 | 2 }, false); }}><NextIcon name="chevron-right" size={12} /></span>
    </button>;
  }
  // Keyboard → / Shift+F10 reuse the pointer paths through custom events.
  function bindRowEvents(element: HTMLButtonElement | null, depth: number, win: WinSample): void {
    if (!element) return;
    (element as HTMLButtonElement & { wnHandlers?: [EventListener, EventListener] }).wnHandlers?.forEach((handler, index) => element.removeEventListener(index ? "wn-info" : "wn-expand", handler));
    const expand: EventListener = () => open(depth, { kind: "ops", id: win.id, top: rowTop(element), depth: depth as 1 | 2 }, false);
    const info: EventListener = () => open(depth, { kind: "info", id: win.id, top: rowTop(element), depth: depth as 1 | 2 }, false);
    element.addEventListener("wn-expand", expand);
    element.addEventListener("wn-info", info);
    (element as HTMLButtonElement & { wnHandlers?: [EventListener, EventListener] }).wnHandlers = [expand, info];
  }
  function groupRow(app: AppKey, group: WinSample[]): JSX.Element {
    const openLevel = levels[0];
    const isOpen = openLevel?.kind === "group" && openLevel.app === app;
    const recent = group[0];
    return <button type="button" role="menuitem" key={`g-${app}`} data-wn-item data-wn-group={app} data-wn-expand="group" data-wn-open={isOpen ? "true" : undefined}
      className={`wn-row wn-group-row${isOpen ? " is-open" : ""}`} aria-haspopup="menu" aria-expanded={isOpen} title={`${APPS[app].name} · ${group.length} 个窗口\n单击切换到最近使用的：${recent.title}`}
      aria-label={`${APPS[app].name}，${group.length} 个窗口`}
      ref={(element) => {
        if (!element) return;
        const holder = element as HTMLButtonElement & { wnExpand?: EventListener };
        if (holder.wnExpand) element.removeEventListener("wn-expand", holder.wnExpand);
        holder.wnExpand = () => open(0, { kind: "group", app, top: rowTop(element) }, false);
        element.addEventListener("wn-expand", holder.wnExpand);
      }}
      onPointerEnter={(event) => open(0, { kind: "group", app, top: rowTop(event.currentTarget) }, true)}
      onMouseDown={(event) => event.preventDefault()} onClick={(event) => { if (event.detail <= 1) activate(recent); }}
      onContextMenu={(event) => { event.preventDefault(); open(0, { kind: "info", id: recent.id, top: rowTop(event.currentTarget), depth: 1 }, false); }}>
      <AppIcon app={app} />
      <span className="wn-row-title"><b>{APPS[app].name}</b><span className="wn-row-sub">{recent.title}</span></span>
      <span className="wn-badges">{group.some((win) => win.foreground) && <span className="wn-chip is-accent">前台</span>}<span className="wn-count">{group.length}</span></span>
      <span className="wn-chevron" aria-hidden><NextIcon name="chevron-right" size={12} /></span>
    </button>;
  }

  // Geometry: columns flow right; when they no longer fit they overlap from the right edge.
  const fitLeft = (left: number, width: number) => Math.max(12, Math.min(left, stageSize.width - width - 12));
  const listWidth = Math.min(menuWidth, stageSize.width - 24);
  const columns: { left: number; width: number }[] = [{ left: 12, width: listWidth }];
  levels.forEach((level) => {
    const prev = columns[columns.length - 1];
    const width = Math.min(level.kind === "info" ? INFO_WIDTH : level.kind === "ops" ? OPS_WIDTH : LIST_WIDTH - 20, stageSize.width - 24);
    columns.push({ left: fitLeft(prev.left + prev.width + 4, width), width });
  });
  const bottomLimit = stageSize.height - 46;
  const clampTop = (top: number, height: number) => Math.max(MENU_TOP, Math.min(top, bottomLimit - height));
  // Tall flyouts (thumbnail on, short window) scroll instead of covering the footer.
  const flyoutStyle = (column: { left: number; width: number }, top: number, height: number) => {
    const clamped = clampTop(top, height);
    return { left: column.left, top: clamped, width: column.width, maxHeight: bottomLimit - clamped };
  };

  function header(win: WinSample, withThumb: boolean): ReactNode {
    const app = APPS[win.app];
    return <div className="wn-head">
      {withThumb && <div className={`wn-thumb${win.minimized ? " is-empty" : ""}`} aria-label="窗口缩略图">
        {win.minimized ? <><AppIcon app={win.app} size={24} /><span>已最小化，暂无画面</span></>
          : thumbReady === win.id ? <img src={thumbnail(win)} alt="" draggable={false} /> : <span className="wn-thumb-skeleton" />}
      </div>}
      <div className="wn-head-main">
        <AppIcon app={win.app} size={24} />
        <span><b title={win.title}>{win.title}</b><small>{app.name} · {app.process}</small></span>
      </div>
    </div>;
  }

  function opsMenu(win: WinSample, depth: number, column: { left: number; width: number }, top: number): JSX.Element {
    const explorer = win.app === "explorer";
    const height = (preview ? 120 : 0) + 56 + (explorer ? 7 : 8) * 30 + 3 * 9 + 38 + 26;
    const item = (key: string, content: ReactNode, onClick: () => void, extra?: { checked?: boolean; danger?: boolean }) => <button type="button" key={key}
      role={extra?.checked === undefined ? "menuitem" : "menuitemcheckbox"} aria-checked={extra?.checked} data-wn-item
      className={`wn-row wn-op${extra?.danger ? " is-danger" : ""}`} onMouseDown={(event) => event.preventDefault()} onClick={onClick}>{content}
      {extra?.checked !== undefined && <span className={`wn-check${extra.checked ? " is-on" : ""}`}>{extra.checked && <Glyph name="check" />}</span>}</button>;
    return <div className="wn-menu wn-flyout" role="menu" data-wn-menu={depth} aria-label="窗口操作" style={flyoutStyle(column, top, height)}
      onPointerEnter={cancelClose} onPointerLeave={scheduleClose} onPointerDown={(event) => event.stopPropagation()} onContextMenu={(event) => event.preventDefault()}>
      {header(win, preview)}
      {item("top", <><NextIcon name="pin" size={14} /><span>置顶</span></>, () => patch(win, { topmost: !win.topmost }, win.topmost ? "已取消置顶" : "已置顶"), { checked: Boolean(win.topmost) })}
      {!explorer && item("pen", <><Glyph name="penetrate" /><span>鼠标穿透</span></>, () => patch(win, { penetrate: !win.penetrate }, win.penetrate ? "已关闭鼠标穿透" : "已开启鼠标穿透"), { checked: Boolean(win.penetrate) })}
      <div className="wn-separator" />
      {item("min", <><Glyph name="min" /><span>{win.minimized ? "还原" : "最小化"}</span></>, () => patch(win, { minimized: !win.minimized, maximized: false }, win.minimized ? "已还原" : "已最小化"))}
      {item("max", <><Glyph name={win.maximized ? "restore" : "max"} /><span>{win.maximized ? "还原大小" : "最大化"}</span></>, () => patch(win, { maximized: !win.maximized, minimized: false }, win.maximized ? "已还原大小" : "已最大化"))}
      {item("center", <><Glyph name="center" /><span>居中</span><span className="wn-hint">移到当前屏幕中央</span></>, () => patch(win, {}, "已居中"))}
      <div className="wn-opacity"><Glyph name="opacity" /><label htmlFor={`wn-opacity-${win.id}`}>不透明度</label>
        <input id={`wn-opacity-${win.id}`} type="range" min={10} max={100} value={win.opacity} data-wn-item
          onChange={(event) => patch(win, { opacity: Number(event.target.value) }, `不透明度 ${event.target.value}%`)} />
        <output htmlFor={`wn-opacity-${win.id}`}>{win.opacity}%</output></div>
      <div className="wn-separator" />
      {item("close", <><NextIcon name="close" size={14} /><span>关闭窗口</span></>, () => removeWindows((other) => other.id === win.id, `已关闭「${win.title}」`))}
      {item("kill", <><Glyph name="kill" /><span>结束进程…</span><span className="wn-hint">PID {win.pid}</span></>, () => { setLevels([]); setConfirm({ win, all: false }); }, { danger: true })}
      <p className="wn-flyout-foot">右键窗口查看信息</p>
    </div>;
  }

  function infoMenu(win: WinSample, depth: number, column: { left: number; width: number }, top: number): JSX.Element {
    const app = APPS[win.app];
    const explorer = win.app === "explorer";
    const [x, y, w, h] = win.rect;
    const fields: [string, string][] = [["标题", win.title], ["句柄", win.handle], ["类名", app.className], ["进程", app.process], ["PID", String(win.pid)], ["路径", app.path], ["位置", win.minimized ? "已最小化" : `${x}, ${y} · ${w} × ${h}`]];
    const height = 56 + fields.length * 30 + 4 * 30 + 3 * 9 + 8;
    const copy = (label: string, value: string) => onNotice(`预览：已复制${label} · ${value}`);
    return <div className="wn-menu wn-flyout wn-info" role="menu" data-wn-menu={depth} aria-label="窗口信息" style={flyoutStyle(column, top, height)}
      onPointerEnter={cancelClose} onPointerLeave={scheduleClose} onPointerDown={(event) => event.stopPropagation()} onContextMenu={(event) => event.preventDefault()}>
      {header(win, false)}
      {fields.map(([label, value]) => <button type="button" role="menuitem" key={label} data-wn-item className="wn-row wn-field" title={`${label}：${value}\n点击复制`} aria-label={`复制${label}：${value}`}
        onMouseDown={(event) => event.preventDefault()} onClick={() => copy(label, value)}>
        <span className="wn-field-label">{label}</span><span className={`wn-field-value${label === "句柄" || label === "PID" || label === "位置" ? " is-mono" : ""}`}>{value}</span><span className="wn-field-copy"><Glyph name="copy" /></span>
      </button>)}
      <button type="button" role="menuitem" data-wn-item className="wn-row wn-op" onMouseDown={(event) => event.preventDefault()} onClick={() => copy("全部信息", fields.map(([l, v]) => `${l}：${v}`).join("\n"))}><NextIcon name="copy" size={14} /><span>复制全部信息</span></button>
      <div className="wn-separator" />
      <button type="button" role="menuitem" data-wn-item className="wn-row wn-op" onMouseDown={(event) => event.preventDefault()} onClick={() => onNotice(`预览：打开进程所在文件夹 · ${app.path}`)}><NextIcon name="folder-open" size={14} /><span>打开进程所在文件夹</span></button>
      {explorer ? <>
        <button type="button" role="menuitem" data-wn-item className="wn-row wn-op" onMouseDown={(event) => event.preventDefault()} onClick={() => onNotice("预览：打开新的 explorer.exe 窗口")}><Glyph name="window" /><span>打开新的资源管理器窗口</span></button>
        <div className="wn-separator" />
        <button type="button" role="menuitem" data-wn-item className="wn-row wn-op is-danger" onMouseDown={(event) => event.preventDefault()} onClick={() => { setLevels([]); setConfirm({ win, all: true }); }}><Glyph name="kill" /><span>重启资源管理器…</span></button>
      </> : <>
        <button type="button" role="menuitem" data-wn-item className="wn-row wn-op" onMouseDown={(event) => event.preventDefault()} onClick={() => removeWindows((other) => APPS[other.app].className === app.className, `已关闭所有 ${app.className} 窗口`)}><NextIcon name="close" size={14} /><span>关闭所有同类窗口</span><span className="wn-hint">{app.className}</span></button>
        <div className="wn-separator" />
        <button type="button" role="menuitem" data-wn-item className="wn-row wn-op is-danger" onMouseDown={(event) => event.preventDefault()} onClick={() => { setLevels([]); setConfirm({ win, all: true }); }}><Glyph name="kill" /><span>结束所有 {app.process} 进程…</span></button>
      </>}
    </div>;
  }

  const groupLevel = levels[0]?.kind === "group" ? levels[0] : undefined;
  const groupWins = groupLevel ? wins.filter((win) => win.app === groupLevel.app) : [];
  const listHeight = 30 + entries.length * (grouping ? 40 : 32) + 30 + 8;
  const confirmTargets = confirm ? wins.filter((win) => confirm.all ? win.app === confirm.win.app : win.pid === confirm.win.pid) : [];

  return <div className="wn-layer" ref={layerRef} style={{ ["--wn-font" as string]: `${menuFont}px` }} onPointerDown={(event) => { if (event.target === event.currentTarget) setLevels([]); }}>
    <div className="wn-menu wn-list" role="menu" data-wn-menu="0" aria-label="窗口" style={{ left: 12, top: MENU_TOP, width: listWidth, maxHeight: bottomLimit - MENU_TOP }}
      onPointerEnter={cancelClose} onPointerLeave={scheduleClose}>
      <div className="wn-list-head"><span>窗口</span><span>{wins.length} 个{grouping ? ` · ${entries.length} 组` : ""}</span></div>
      <div className="wn-list-rows" style={{ maxHeight: Math.max(120, Math.min(listHeight, bottomLimit - MENU_TOP) - 30 - 30) }}>
        {entries.map((entry) => entry.kind === "window" ? windowRow(entry.win, 0) : groupRow(entry.app, entry.wins))}
        {!entries.length && <div className="wn-empty">没有可切换的窗口</div>}
      </div>
      <div className="wn-list-hints"><span>单击切换</span><i>·</i><span>悬停操作</span><i>·</i><span>右键信息</span></div>
    </div>
    {levels.map((level, depth) => {
      const column = columns[depth + 1];
      if (level.kind === "group") {
        const height = 30 + groupWins.length * 32 + 8;
        return <div key={`group-${level.app}`} className="wn-menu wn-list wn-group-menu" role="menu" data-wn-menu={depth + 1} aria-label={`${APPS[level.app].name} 窗口`}
          style={{ left: column.left, top: clampTop(level.top, height), width: column.width }} onPointerEnter={cancelClose} onPointerLeave={scheduleClose} onPointerDown={(event) => event.stopPropagation()}>
          <div className="wn-list-head"><span>{APPS[level.app].name}</span><span>{groupWins.length} 个窗口</span></div>
          {groupWins.map((win) => windowRow(win, depth + 1))}
        </div>;
      }
      const win = byId(level.id);
      if (!win) return null;
      return <div key={`${level.kind}-${level.id}`} style={{ display: "contents" }}>{level.kind === "ops" ? opsMenu(win, depth + 1, column, level.top) : infoMenu(win, depth + 1, column, level.top)}</div>;
    })}
    {confirm && <div className="wt-confirm-layer" onPointerDown={(event) => event.stopPropagation()}><div className="wt-confirm" role="alertdialog" aria-modal="true" aria-labelledby="wn-confirm-title">
      <h3 id="wn-confirm-title">{confirm.all ? (confirm.win.app === "explorer" ? "重启资源管理器？" : `结束所有 ${APPS[confirm.win.app].process} 进程？`) : `结束 ${APPS[confirm.win.app].process}（PID ${confirm.win.pid}）？`}</h3>
      <p>{confirm.win.app === "explorer" && confirm.all ? "任务栏与所有资源管理器窗口会短暂消失后重新打开。" : `将一起关闭 ${confirmTargets.length} 个窗口，未保存的内容会丢失。`}</p>
      <ul className="wn-confirm-list">{confirmTargets.slice(0, 4).map((win) => <li key={win.id}><AppIcon app={win.app} size={14} /><span>{win.title}</span></li>)}{confirmTargets.length > 4 && <li className="is-more">还有 {confirmTargets.length - 4} 个…</li>}</ul>
      <div><button type="button" onClick={() => setConfirm(null)} autoFocus>取消</button><button type="button" className="wt-danger" onClick={() => {
        const target = confirm;
        setConfirm(null);
        if (target.all && target.win.app === "explorer") { onNotice("预览：已重启资源管理器"); return; }
        removeWindows((win) => target.all ? win.app === target.win.app : win.pid === target.win.pid, `已结束 ${APPS[target.win.app].process}`);
      }}>{confirm.all && confirm.win.app === "explorer" ? "重启" : "结束进程"}</button></div>
    </div></div>}
  </div>;
}

/** `window_menu::group_window_infos`: first-seen order, single windows stay plain rows. */
function groupEntries(wins: WinSample[]): Entry[] {
  const order: AppKey[] = [];
  const buckets = new Map<AppKey, WinSample[]>();
  for (const win of wins) {
    if (!buckets.has(win.app)) { buckets.set(win.app, []); order.push(win.app); }
    buckets.get(win.app)!.push(win);
  }
  return order.map((app) => {
    const group = buckets.get(app)!;
    return group.length === 1 ? { kind: "window", win: group[0] } : { kind: "group", app, wins: group };
  });
}
