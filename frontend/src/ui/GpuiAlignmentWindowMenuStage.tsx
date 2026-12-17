import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent as ReactPointerEvent } from "react";
import tokens from "../../../ui-design/clip-main.tokens.json";
import { NextIcon, type NextIconName } from "./GpuiAlignmentNextStage";
import { GpuiAlignmentClipboardHubStage, type ClipHubLayout, type ClipHubState } from "./GpuiAlignmentClipboardHubStage";
import { GpuiAlignmentWindowMenuNext } from "./GpuiAlignmentWindowMenuNext";
import { GpuiAlignmentFileExplorerStage } from "./GpuiAlignmentFileExplorerStage";
import { FILE_MENU_TARGETS, GpuiAlignmentFileMenuNext, type FileMenuTarget } from "./GpuiAlignmentFileMenuNext";
import { GpuiAlignmentFileMenuPin, GpuiAlignmentFileMenuTree } from "./GpuiAlignmentFileMenuFlows";
import { GpuiAlignmentFileMenuLine } from "./GpuiAlignmentFileMenuLine";
import { DEFAULT_SUPER_MENU_SETTINGS, SuperMenuSettingsGear, SuperMenuSettingsPanel, type SuperMenuSettings } from "./GpuiAlignmentSuperMenuSettings";
import "./GpuiAlignmentWindowMenuStage.css";
import { MENU_CATEGORIES, visibleMenuCategories, type MenuCategoryId as MenuCategory } from "./SuperMenuCategoryPicker";

const CATEGORY_WHEEL_THRESHOLD = 40;
const CATEGORY_WHEEL_IDLE_MS = 200;
const CATEGORY_WHEEL_INTERVAL_MS = 120;

type WindowSample = {
  id: string;
  title: string;
  app: string;
  processId: number;
  processName: string;
  processPath: string;
  handle: string;
  className: string;
  kind: "code" | "browser" | "folder" | "image" | "text";
  topmost: boolean;
  centered?: boolean;
  penetrate?: boolean;
  opacity: number;
  minimized: boolean;
  maximized: boolean;
};

const TRIGGER_WINDOW = "code-project";
const SAMPLE_WINDOWS: WindowSample[] = [
  { id: TRIGGER_WINDOW, title: "ClipHost — Visual Studio Code", app: "VS Code", processId: 4208, processName: "Code.exe", processPath: "C:\\Program Files\\Microsoft VS Code\\Code.exe", handle: "0x000A032E", className: "Chrome_WidgetWin_1", kind: "code", topmost: false, opacity: 100, minimized: false, maximized: false },
  { id: "code-notes", title: "设计说明 — Visual Studio Code", app: "VS Code", processId: 4208, processName: "Code.exe", processPath: "C:\\Program Files\\Microsoft VS Code\\Code.exe", handle: "0x000B0442", className: "Chrome_WidgetWin_1", kind: "code", topmost: true, opacity: 85, minimized: false, maximized: false },
  { id: "browser-design", title: "界面参考 — Microsoft Edge", app: "Microsoft Edge", processId: 7360, processName: "msedge.exe", processPath: "C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe", handle: "0x000C057A", className: "Chrome_WidgetWin_1", kind: "browser", topmost: false, opacity: 100, minimized: false, maximized: true },
  { id: "browser-docs", title: "开发文档 — Microsoft Edge", app: "Microsoft Edge", processId: 7360, processName: "msedge.exe", processPath: "C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe", handle: "0x000C0620", className: "Chrome_WidgetWin_1", kind: "browser", topmost: false, opacity: 100, minimized: false, maximized: false },
  { id: "files", title: "项目资料", app: "资源管理器", processId: 5680, processName: "explorer.exe", processPath: "C:\\Windows\\explorer.exe", handle: "0x000F024C", className: "CabinetWClass", kind: "folder", topmost: false, opacity: 100, minimized: false, maximized: false },
  { id: "photos", title: "界面草图.png — 照片", app: "照片", processId: 9824, processName: "Photos.exe", processPath: "C:\\Program Files\\WindowsApps\\Photos\\Photos.exe", handle: "0x000D0638", className: "WinUIDesktopWin32WindowClass", kind: "image", topmost: false, opacity: 75, minimized: false, maximized: false },
  { id: "notes", title: "待办事项 — 记事本", app: "记事本", processId: 11640, processName: "Notepad.exe", processPath: "C:\\Windows\\System32\\Notepad.exe", handle: "0x000E029A", className: "Notepad", kind: "text", topmost: false, opacity: 100, minimized: true, maximized: false }
];

type Submenu = { id: string; mode: "info" | "manage" };
type PanelFrame = { left: number; top: number; width: number; height: number };
type WorkspaceSize = { width: number; height: number };
const PANEL_MIN_HEIGHT = 360;
const DEFAULT_WORKSPACE_SIZE: WorkspaceSize = {
  width: tokens.fileBrowserProposal.menuWidth - 24,
  height: tokens.fileBrowserProposal.menuHeight - 116 - 48 - 34
};
function constrainPanel(frame: PanelFrame, bounds: WorkspaceSize): PanelFrame {
  const width = Math.min(bounds.width, Math.max(tokens.fileBrowserProposal.minPanelWidth, frame.width));
  const height = Math.min(bounds.height, Math.max(PANEL_MIN_HEIGHT, frame.height));
  return { width, height, left: Math.max(0, Math.min(frame.left, bounds.width - width)), top: Math.max(0, Math.min(frame.top, bounds.height - height)) };
}
function initialPanelFrame(index: number, bounds = DEFAULT_WORKSPACE_SIZE): PanelFrame {
  const width = Math.max(tokens.fileBrowserProposal.minPanelWidth, (bounds.width - 12) / 2);
  return constrainPanel({ left: index * (width + 12), top: 0, width, height: Math.min(480, bounds.height - 32) }, bounds);
}
function resizePanel(frame: PanelFrame, width: number, height: number, bounds: WorkspaceSize): PanelFrame {
  return { ...frame,
    width: Math.min(bounds.width - frame.left, Math.max(tokens.fileBrowserProposal.minPanelWidth, width)),
    height: Math.min(bounds.height - frame.top, Math.max(PANEL_MIN_HEIGHT, height)) };
}
type PanelGesture = {
  id: string; pointerId: number; mode: "move" | "resize"; target: HTMLElement;
  clientX: number; clientY: number; scaleX: number; scaleY: number; frame: PanelFrame;
};
type BrowserPanel = {
  id: string;
  number: number;
  initialLocation: string;
  path: string;
  frame: PanelFrame;
  stack: number;
  openRequest?: { path: string; sequence: number };
};
function panelLocationName(path: string): string {
  if (!path) return "主页";
  const trimmed = path.replace(/[\\/]+$/, "");
  return trimmed.slice(Math.max(trimmed.lastIndexOf("\\"), trimmed.lastIndexOf("/")) + 1);
}
function appIcon(kind: WindowSample["kind"]): NextIconName {
  return kind === "folder" ? "folder-open" : kind === "browser" ? "link" : kind;
}
function infoFields(sample: WindowSample): [string, string][] {
  return [["Title", sample.title], ["句柄", sample.handle], ["类名", sample.className], ["进程名", sample.processName], ["进程 ID", String(sample.processId)], ["进程路径", sample.processPath], ["位置", sample.centered ? "370, 160 · 1180 × 760" : "144, 96 · 1180 × 760"]];
}

// `next` is the confirmed docked browser; `toggle` / `pin` / `tree` are the
// 2026-10-28 open-and-fold proposals A / B / C built on the same root rows;
// `line` is proposal D, the same rows hung on a line behind the top edge.
export type FileLayout = "next" | "toggle" | "pin" | "tree" | "line" | "menu" | "browser";
const FILE_LAYOUTS: readonly FileLayout[] = ["next", "toggle", "pin", "tree", "line", "menu", "browser"];
const FILE_FLOW_LAYOUTS: readonly FileLayout[] = ["next", "toggle", "pin", "tree", "line"];
export const DEFAULT_FILE_LAYOUT: FileLayout = "pin";
const FILE_LAYOUT_LABELS: Record<FileLayout, string> = { next: "当前", toggle: "A 再点收起", pin: "B 看一眼·钉住", tree: "C 原地展开", line: "D 晾衣绳·贴顶", menu: "旧·目录菜单", browser: "旧·文件窗口" };

// 2026-10-28: the overlay's category bar sat at the top of the screen while the
// menu opens at the pointer, so switching or reaching the gear meant a long trip.
// `strip` rides directly above the menu with the gear attached; `top` keeps the
// confirmed 670×88 bar for comparison.
type MenuBarLayout = "strip" | "top";
const STRIP_TOP = 62;
const SETTINGS_PANEL_WIDTH = 340;
const SETTINGS_PANEL_PREFERRED_HEIGHT = 500;

function setStageParam(key: string, value: string | null): void {
  const next = new URL(window.location.href);
  if (value === null) next.searchParams.delete(key); else next.searchParams.set(key, value);
  window.history.replaceState(null, "", next);
}

/** Fixed samples only: no system window, focus, clipboard, or process access. */
export function GpuiAlignmentWindowMenuStage(): JSX.Element {
  const [windows, setWindows] = useState(() => SAMPLE_WINDOWS.map((sample) => ({ ...sample })));
  const [submenu, setSubmenu] = useState<Submenu | null>(null);
  const stageParams = new URLSearchParams(window.location.search);
  // The file category opens on the 2026-10-28 pinned-column flow; `next` is
  // the confirmed docked browser, `menu` / `browser` the older modes.
  const [fileLayout, setFileLayout] = useState<FileLayout>(() => FILE_LAYOUTS.find((value) => value === stageParams.get("fileLayout")) ?? DEFAULT_FILE_LAYOUT);
  const fileFlow = FILE_FLOW_LAYOUTS.includes(fileLayout);
  const [fileTarget, setFileTarget] = useState<FileMenuTarget>(() => FILE_MENU_TARGETS.find((item) => item.id === stageParams.get("fileTarget"))?.id ?? "dialog");
  const fileKeys = useRef<((event: KeyboardEvent<HTMLElement>) => boolean) | null>(null);
  const fileBrowserLayout = fileLayout === "browser";
  const [category, setCategory] = useState<MenuCategory>(() => MENU_CATEGORIES.find((item) => item.id === stageParams.get("menuCategory"))?.id ?? "window");
  const [clipLayout, setClipLayout] = useState<ClipHubLayout>(stageParams.get("clipLayout") === "menu" ? "menu" : "panel");
  const [menuBar, setMenuBar] = useState<MenuBarLayout>(stageParams.get("menuBar") === "top" ? "top" : "strip");
  const stripRef = useRef<HTMLDivElement>(null);
  const [stripWidth, setStripWidth] = useState(0);
  const clipState: ClipHubState = stageParams.get("clipState") === "empty" ? "empty" : stageParams.get("clipState") === "loading" ? "loading" : "ready";
  const clipKeys = useRef<((event: KeyboardEvent<HTMLElement>) => boolean) | null>(null);
  const [clipEpoch, setClipEpoch] = useState(0);
  // 2026-10-23 window category proposal; `windowLayout=current` keeps the confirmed menu for comparison.
  const [windowLayout, setWindowLayout] = useState<"next" | "current">(stageParams.get("windowLayout") === "current" ? "current" : "next");
  // 2026-10-23 in-menu settings: live values replace the trailing "设置" row.
  const [menuSettings, setMenuSettings] = useState<SuperMenuSettings>(() => ({ ...DEFAULT_SUPER_MENU_SETTINGS,
    grouping: stageParams.get("windowGroup") === "1", showWindowThumbnail: stageParams.get("windowPreview") === "1", preferInternalBrowser: fileBrowserLayout }));
  const [settingsOpen, setSettingsOpen] = useState(stageParams.get("menuSettings") === "1");
  const [editingWidth, setEditingWidth] = useState<number | null>(null);
  const visible = visibleMenuCategories(menuSettings.visibleCategories);
  const hideStrip = menuBar === "strip" && visible.length === 1 && menuSettings.categoryBarMode === "auto";
  const winKeys = useRef<((event: KeyboardEvent<HTMLElement>) => boolean) | null>(null);
  const categoryRef = useRef<HTMLElement>(null);
  const categoryWheel = useRef({ accumulated: 0, direction: 0, mode: -1, lastEvent: 0, lastSwitch: -Infinity });
  const [notice, setNotice] = useState("");
  const [dismissed, setDismissed] = useState(false);
  const [browserPanels, setBrowserPanels] = useState<BrowserPanel[]>(() => [
    { id: "file-panel-1", number: 1, initialLocation: "", path: "", frame: initialPanelFrame(0), stack: 2 },
    { id: "file-panel-2", number: 2, initialLocation: "D:\\项目", path: "D:\\项目", frame: initialPanelFrame(1), stack: 1 }
  ]);
  const [activeBrowserPanel, setActiveBrowserPanel] = useState<string | undefined>("file-panel-1");
  const nextPanelNumber = useRef(3);
  const nextPanelStack = useRef(3);
  const panelElements = useRef(new Map<string, HTMLElement>());
  const workspaceRef = useRef<HTMLDivElement>(null);
  const workspaceSize = useRef(DEFAULT_WORKSPACE_SIZE);
  const panelGesture = useRef<PanelGesture>();
  const [interacting, setInteracting] = useState<"move" | "resize">();
  const [confirmProcess, setConfirmProcess] = useState<WindowSample | null>(null);
  const [size, setSize] = useState({ width: 640, height: 480 });
  const rootRef = useRef<HTMLElement>(null);
  const browserRef = useRef<HTMLDivElement>(null);
  const closeTimer = useRef<ReturnType<typeof setTimeout>>();
  const rowRefs = useRef(new Map<string, HTMLButtonElement>());
  const selected = windows.find((sample) => sample.id === submenu?.id);
  const selectedIndex = windows.findIndex((sample) => sample.id === selected?.id);
  const processWindows = windows.filter((sample) => sample.processId === confirmProcess?.processId);
  const fileBrowserVisible = fileBrowserLayout && !dismissed && category === "file";

  useEffect(() => {
    // The browser stays mounted while hidden; return keyboard ownership to the
    // visible menu instead of leaving it in a hidden input or file row.
    if (fileBrowserLayout && !fileBrowserVisible) { finishPanelGesture(); rootRef.current?.focus({ preventScroll: true }); }
  }, [fileBrowserLayout, fileBrowserVisible]);

  useEffect(() => {
    const workspace = workspaceRef.current;
    if (!workspace) return;
    const observer = new ResizeObserver(([entry]) => {
      const bounds = { width: entry.contentRect.width, height: entry.contentRect.height };
      // display:none keeps every panel's geometry and navigation intact.
      if (bounds.width <= 0 || bounds.height <= 0) return;
      workspaceSize.current = bounds;
      setBrowserPanels((old) => {
        let changed = false;
        const next = old.map((panel) => {
          const frame = constrainPanel(panel.frame, bounds);
          if (Object.keys(frame).every((key) => frame[key as keyof PanelFrame] === panel.frame[key as keyof PanelFrame])) return panel;
          changed = true; return { ...panel, frame };
        });
        return changed ? next : old;
      });
    });
    observer.observe(workspace);
    return () => observer.disconnect();
  }, [fileBrowserLayout]);

  useEffect(() => {
    const cancel = () => finishPanelGesture();
    window.addEventListener("blur", cancel);
    return () => { window.removeEventListener("blur", cancel); finishPanelGesture(); };
  }, []);

  useEffect(() => {
    const root = rootRef.current;
    if (!root) return;
    const observer = new ResizeObserver(([entry]) => setSize({ width: entry.contentRect.width, height: entry.contentRect.height }));
    observer.observe(root);
    return () => { observer.disconnect(); clearTimeout(closeTimer.current); };
  }, []);

  useEffect(() => {
    const wheel = categoryWheel.current;
    wheel.accumulated = 0;
    wheel.direction = 0;
    wheel.mode = -1;
    wheel.lastEvent = 0;
    const bar = categoryRef.current;
    if (!bar) return;
    const onWheel = (event: WheelEvent): void => {
      const wheel = categoryWheel.current;
      if (event.ctrlKey || event.shiftKey || event.altKey || event.metaKey
        || !Number.isFinite(event.deltaY) || !Number.isFinite(event.deltaX)
        || Math.abs(event.deltaY) <= Math.abs(event.deltaX)) {
        wheel.accumulated = 0;
        wheel.direction = 0;
        return;
      }
      event.preventDefault();
      event.stopPropagation();
      const now = performance.now();
      const direction = Math.sign(event.deltaY);
      if (direction !== wheel.direction || event.deltaMode !== wheel.mode || now - wheel.lastEvent >= CATEGORY_WHEEL_IDLE_MS) wheel.accumulated = 0;
      wheel.direction = direction;
      wheel.mode = event.deltaMode;
      wheel.lastEvent = now;
      if (event.deltaMode === WheelEvent.DOM_DELTA_PIXEL || Math.abs(event.deltaY) < 1) {
        if (now - wheel.lastSwitch < CATEGORY_WHEEL_INTERVAL_MS) { wheel.accumulated = 0; return; }
        wheel.accumulated += event.deltaY;
        const threshold = event.deltaMode === WheelEvent.DOM_DELTA_PIXEL ? CATEGORY_WHEEL_THRESHOLD : 1;
        if (Math.abs(wheel.accumulated) < threshold) return;
      }
      wheel.accumulated = 0;
      wheel.lastSwitch = now;
      cancelClose();
      setSubmenu(null);
      setCategory((current) => {
        const index = visible.findIndex((item) => item.id === current);
        return visible[(index + direction + visible.length) % visible.length].id;
      });
    };
    // React's delegated wheel listener is passive; the category gesture must
    // not also scroll the surrounding design workbench.
    bar.addEventListener("wheel", onWheel, { passive: false });
    return () => bar.removeEventListener("wheel", onWheel);
  }, [dismissed, menuBar, menuSettings.visibleCategories, hideStrip, fileLayout]);
  useLayoutEffect(() => {
    // The strip sizes to its labels; the settings flyout docks to its right end.
    const width = stripRef.current?.offsetWidth ?? 0;
    if (width !== stripWidth) setStripWidth(width);
  });

  function changeCategory(next: MenuCategory): void {
    cancelClose();
    categoryWheel.current.accumulated = 0;
    categoryWheel.current.direction = 0;
    setCategory(next);
    setSubmenu(null);
    setNotice("");
  }
  function cancelClose(): void { clearTimeout(closeTimer.current); }
  function toggleSettings(open: boolean): void { setEditingWidth(null); setSettingsOpen(open); setStageParam("menuSettings", open ? "1" : null); }
  function changeSetting<K extends keyof SuperMenuSettings>(key: K, value: SuperMenuSettings[K]): void {
    if (key === "visibleCategories" || key === "categoryBarMode") setEditingWidth(stripRight - stripLeft);
    if (key === "visibleCategories") {
      const next = visibleMenuCategories(String(value));
      if (!next.some((item) => item.id === category)) changeCategory(next.find((item) => item.id === "favor")?.id ?? next[0].id);
    }
    setMenuSettings((old) => ({ ...old, [key]: value }));
    setNotice(key === "visibleCategories" || key === "categoryBarMode" ? "分类栏已更新 · 固定样例" : `预览：已保存「${String(key)}」并刷新菜单`);
  }
  function leaveMenus(): void { cancelClose(); closeTimer.current = setTimeout(() => setSubmenu(null), 240); }
  function openMenu(id: string, mode: Submenu["mode"], fromHover = false): void {
    cancelClose();
    setSubmenu((old) => fromHover && old?.id === id && old.mode === "info" && mode === "manage" ? old : { id, mode });
  }
  function updateSelected(patch: Partial<WindowSample>, message: string): void {
    if (!selected) return;
    setWindows((old) => old.map((sample) => sample.id === selected.id ? { ...sample, ...patch } : sample));
    setNotice(message);
  }
  function activateWindow(sample: WindowSample): void {
    cancelClose();
    setNotice(`预览：激活「${sample.title}」`);
    setSubmenu(null);
    setDismissed(true);
  }
  function reset(): void {
    cancelClose(); setWindows(SAMPLE_WINDOWS.map((sample) => ({ ...sample }))); setSubmenu(null); setConfirmProcess(null); setDismissed(false); setNotice(""); setClipEpoch((old) => old + 1); changeCategory(category === "clipboard" ? "clipboard" : visible[0].id);
  }
  function copy(label: string, value: string): void { setNotice(`预览：复制${label} · ${value}`); }
  function dismissBrowserMenu(): void {
    rootRef.current?.focus({ preventScroll: true });
    setDismissed(true); setSubmenu(null);
  }
  function activateBrowserPanel(id: string): void {
    setActiveBrowserPanel(id);
    const stack = nextPanelStack.current++;
    setBrowserPanels((old) => old.map((panel) => panel.id === id ? { ...panel, stack } : panel));
  }
  function beginPanelGesture(event: ReactPointerEvent<HTMLElement>, panel: BrowserPanel, mode: "move" | "resize"): void {
    if (event.button !== 0 || (event.target instanceof HTMLElement && event.target.closest("[data-panel-close]"))) return;
    const workspace = workspaceRef.current;
    if (!workspace) return;
    const rect = workspace.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    event.preventDefault(); event.stopPropagation();
    const target = event.currentTarget;
    target.setPointerCapture(event.pointerId);
    panelGesture.current = { id: panel.id, pointerId: event.pointerId, mode, target, clientX: event.clientX, clientY: event.clientY,
      scaleX: workspace.clientWidth / rect.width, scaleY: workspace.clientHeight / rect.height, frame: { ...panel.frame } };
    setInteracting(mode);
  }
  function movePanelGesture(event: ReactPointerEvent<HTMLElement>): void {
    const gesture = panelGesture.current;
    if (!gesture || gesture.pointerId !== event.pointerId) return;
    event.preventDefault(); event.stopPropagation();
    const deltaX = (event.clientX - gesture.clientX) * gesture.scaleX;
    const deltaY = (event.clientY - gesture.clientY) * gesture.scaleY;
    const frame = gesture.mode === "move"
      ? constrainPanel({ ...gesture.frame, left: gesture.frame.left + deltaX, top: gesture.frame.top + deltaY }, workspaceSize.current)
      : resizePanel(gesture.frame, gesture.frame.width + deltaX, gesture.frame.height + deltaY, workspaceSize.current);
    setBrowserPanels((old) => old.map((panel) => panel.id === gesture.id ? { ...panel, frame } : panel));
  }
  function finishPanelGesture(): void {
    const gesture = panelGesture.current;
    panelGesture.current = undefined;
    if (gesture?.target.hasPointerCapture(gesture.pointerId)) gesture.target.releasePointerCapture(gesture.pointerId);
    setInteracting(undefined);
  }
  function addBrowserPanel(requestedPath?: string): void {
    const path = requestedPath ?? browserPanels.find((panel) => panel.id === activeBrowserPanel)?.path ?? "";
    const number = nextPanelNumber.current++;
    const id = `file-panel-${number}`;
    const active = browserPanels.find((panel) => panel.id === activeBrowserPanel);
    const base = active?.frame ?? initialPanelFrame(0, workspaceSize.current);
    const frame = constrainPanel({ ...base, left: base.left + (active ? 28 : 0), top: base.top + (active ? 28 : 0) }, workspaceSize.current);
    const stack = nextPanelStack.current++;
    setBrowserPanels((old) => [...old, { id, number, initialLocation: path, path, frame, stack }]);
    setActiveBrowserPanel(id);
  }
  function closeBrowserPanel(id: string): void {
    if (panelGesture.current?.id === id) finishPanelGesture();
    const remaining = browserPanels.filter((panel) => panel.id !== id);
    if (panelElements.current.get(id)?.contains(document.activeElement)) rootRef.current?.focus({ preventScroll: true });
    setBrowserPanels(remaining);
    if (activeBrowserPanel === id) setActiveBrowserPanel(remaining.reduce<BrowserPanel | undefined>((front, panel) => !front || panel.stack > front.stack ? panel : front, undefined)?.id);
  }
  function updatePanelLocation(id: string, path: string): void {
    setBrowserPanels((old) => old.some((panel) => panel.id === id && panel.path !== path)
      ? old.map((panel) => panel.id === id ? { ...panel, path } : panel) : old);
  }
  function tryMenuFolder(): void {
    if (menuSettings.preferInternalBrowser) {
      setDismissed(false); changeCategory("file");
      const target = browserPanels.find((panel) => panel.id === activeBrowserPanel) ?? browserPanels[0];
      if (target) {
        activateBrowserPanel(target.id);
        setBrowserPanels((old) => old.map((panel) => panel.id === target.id ? { ...panel, openRequest: { path: "D:\\项目", sequence: (panel.openRequest?.sequence ?? 0) + 1 } } : panel));
      } else addBrowserPanel("D:\\项目");
      setNotice("预览：在超级菜单中浏览「项目」，菜单保持打开");
    } else {
      setNotice("预览：使用系统资源管理器打开 D:\\项目");
      dismissBrowserMenu();
    }
  }
  function onKeyDown(event: KeyboardEvent<HTMLElement>): void {
    if (event.defaultPrevented || event.nativeEvent.isComposing || event.key === "Process" || event.keyCode === 229 || event.ctrlKey || event.altKey || event.metaKey) return;
    // Embedded browsing owns its text/IME/navigation and Escape chain. Let its
    // onDismiss callback hide the parent only after local input handling.
    if (event.target instanceof HTMLElement && event.target.closest(".file-explorer-preview") && browserRef.current?.contains(event.target)) return;
    if (settingsOpen && event.key === "Escape" && !event.shiftKey) {
      event.preventDefault(); event.stopPropagation(); toggleSettings(false);
      return;
    }
    if (category === "window" && windowLayout === "next" && !dismissed) {
      if (winKeys.current?.(event)) { event.preventDefault(); event.stopPropagation(); }
      else if (event.key === "Escape" && !event.shiftKey) { event.preventDefault(); event.stopPropagation(); setDismissed(true); }
      return;
    }
    if (category === "file" && fileFlow && !dismissed && fileKeys.current?.(event)) { event.preventDefault(); event.stopPropagation(); return; }
    if (event.key === "Escape" && !event.shiftKey) {
      event.preventDefault(); event.stopPropagation();
      if (confirmProcess) setConfirmProcess(null);
      else if (submenu) setSubmenu(null);
      else setDismissed(true);
      return;
    }
    if (category === "clipboard") {
      if (clipKeys.current?.(event)) { event.preventDefault(); event.stopPropagation(); }
      return;
    }
    const target = event.target instanceof HTMLElement ? event.target.closest<HTMLButtonElement>("[data-window-option]") : null;
    const id = target?.dataset.windowOption;
    if (!id || confirmProcess) return;
    if (event.key === "ContextMenu" || event.key === "F10" && event.shiftKey) {
      event.preventDefault(); openMenu(id, "info");
    } else if (!event.shiftKey && event.key === "Enter") {
      event.preventDefault();
      const sample = windows.find((item) => item.id === id);
      if (sample && !event.repeat) activateWindow(sample);
    } else if (!event.shiftKey && event.key === "ArrowRight") {
      event.preventDefault(); openMenu(id, "manage");
    } else if (!event.shiftKey && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
      event.preventDefault();
      const index = windows.findIndex((sample) => sample.id === id);
      const next = windows[(index + (event.key === "ArrowDown" ? 1 : -1) + windows.length) % windows.length];
      rowRefs.current.get(next.id)?.focus({ preventScroll: true }); openMenu(next.id, "manage");
    }
  }

  const barWidth = Math.min(670, size.width - 136);
  const gearLeft = (size.width + barWidth) / 2 + 12;
  const stripBar = menuBar === "strip";
  // 2026-10-28: switching category never moves the strip, and every category's
  // content starts at the same top below it; only widths differ to the right.
  const stripLeft = 12;
  const stripRight = stripLeft + Math.max(stripWidth, editingWidth ?? 0, category === "file" ? 240 : menuSettings.menuMaxWidth);
  const labelledWidth = 51 + visible.reduce((sum, item) => sum + (item.id === "clipboard" ? 83 : 70), 0);
  const iconsOnly = menuSettings.categoryBarMode === "icons" || (menuSettings.categoryBarMode === "auto" && visible.length >= 5)
    || labelledWidth > size.width - 24;
  // The file target/hint line rides in the strip row instead of pushing the
  // file root 20px lower than the other categories.
  // 2026-10-30 (GPUI `file_hint`): a solid capsule floating 6px above the
  // strip from its left edge; beside the strip it read as one cluttered bar.
  const fileHintAt: CSSProperties | null = !stripBar ? { left: 14, top: 96, maxWidth: size.width - 28 }
    : settingsOpen ? null : { left: stripLeft, top: STRIP_TOP - 6 - 26, maxWidth: size.width - 12 - stripLeft, height: 26, padding: "0 5px 0 9px",
      border: "1px solid var(--gpui-border)", borderRadius: 999, background: "var(--gpui-surface)", color: "var(--gpui-textSecondary)",
      boxShadow: "0 4px 6px -1px rgb(0 0 0 / .1), 0 2px 4px -2px rgb(0 0 0 / .1)" };
  const settingsBeside = stripRight + 8 + SETTINGS_PANEL_WIDTH <= size.width - 12;
  const settingsLeft = stripLeft - 8 - SETTINGS_PANEL_WIDTH >= 12;
  const besideTop = Math.max(12, Math.min(STRIP_TOP, size.height - 12 - SETTINGS_PANEL_PREFERRED_HEIGHT));
  // Same order as GPUI `settings_panel_origin`: right of the gear, left of the
  // strip, else below the strip at the screen edge.
  const settingsStyle: CSSProperties = !stripBar ? { left: Math.max(12, gearLeft + 44 - SETTINGS_PANEL_WIDTH), top: 116, maxHeight: size.height - 116 - 46 }
    : settingsBeside ? { left: stripRight + 8, top: besideTop, maxHeight: size.height - besideTop - 46 }
    : settingsLeft ? { left: stripLeft - 8 - SETTINGS_PANEL_WIDTH, top: besideTop, maxHeight: size.height - besideTop - 46 }
    : { left: Math.max(12, size.width - SETTINGS_PANEL_WIDTH - 12), top: STRIP_TOP + 48, maxHeight: size.height - STRIP_TOP - 48 - 46 };
  const categoryTabs = visible.map((item) => <button type="button" role="tab" key={item.id} aria-label={item.label} className={`wt-category${category === item.id ? " is-active" : ""}`}
    aria-selected={category === item.id} title={stripBar ? `${item.label}（右键：${item.label}设置）` : item.label} onMouseDown={(event) => event.preventDefault()} onClick={() => changeCategory(item.id)}
    onContextMenu={stripBar ? (event) => { event.preventDefault(); changeCategory(item.id); toggleSettings(true); } : undefined}>
    <NextIcon name={item.icon} size={stripBar ? 15 : 28} /><span>{item.label}</span>
  </button>);
  const childWidth = Math.min(300, size.width - 24);
  const childX = size.width >= 630 ? 318 : Math.max(12, size.width - childWidth - 12);
  const childHeight = submenu?.mode === "manage" ? 304 : 296;
  const childY = Math.max(124, Math.min(161 + Math.max(0, selectedIndex) * 28, size.height - childHeight - 48));

  return <section className={`gpui-align-stage wt-stage${fileBrowserLayout ? " wt-stage--file-browser" : ""}`} data-gpui-alignment-stage="window-menu" aria-label={fileBrowserLayout ? "超级菜单文件浏览整合预览" : "窗口信息菜单设计预览"} ref={rootRef} tabIndex={0} onKeyDown={onKeyDown}
    onPointerDown={(event) => { if (event.target === event.currentTarget) { setSubmenu(null); toggleSettings(false); } }}>
    {dismissed ? <div className="wt-dismissed"><p>超级菜单已收起</p><button type="button" className="wt-reopen" onClick={() => { setDismissed(false); setNotice(""); }}>重新打开</button></div> : <>
      {/* D stands in for the whole screen: its line replaces the menu chrome. */}
      {hideStrip || (category === "file" && fileLayout === "line") ? null : stripBar ? <div className={`wt-strip${iconsOnly ? " is-icon-only" : ""}`} ref={stripRef} style={{ left: stripLeft, top: STRIP_TOP }}>
        <nav className="wt-categories" role="tablist" aria-label="超级菜单分类" ref={categoryRef}
          onPointerLeave={() => { categoryWheel.current.accumulated = 0; categoryWheel.current.direction = 0; }}>{categoryTabs}</nav>
        <span className="wt-strip-divider" aria-hidden />
        <SuperMenuSettingsGear strip open={settingsOpen} onToggle={() => toggleSettings(!settingsOpen)} />
      </div> : <>
        <nav className="wt-categories" role="tablist" aria-label="超级菜单分类" ref={categoryRef} style={{ width: barWidth }}
          onPointerLeave={() => { categoryWheel.current.accumulated = 0; categoryWheel.current.direction = 0; }}>{categoryTabs}</nav>
        <SuperMenuSettingsGear open={settingsOpen} onToggle={() => toggleSettings(!settingsOpen)} style={{ left: gearLeft, top: 34 }} />
      </>}
      {category === "window" && windowLayout === "next" && <GpuiAlignmentWindowMenuNext key={clipEpoch} grouping={menuSettings.grouping} preview={menuSettings.showWindowThumbnail}
        menuFont={menuSettings.menuFontSize} menuWidth={menuSettings.menuMaxWidth} keyHandler={winKeys} stageSize={size}
        onNotice={setNotice} onDismiss={() => setDismissed(true)} />}
      {((category === "file" && fileLayout === "menu") || category === "favor" || category === "bookmarks" || category === "text") && <SampleMenu category={category} settings={menuSettings} stageHeight={size.height} />}
      {settingsOpen && <SuperMenuSettingsPanel category={category} settings={menuSettings} onChange={changeSetting} onClose={() => toggleSettings(false)}
        onLink={(target) => setNotice(target === "dirs" ? "预览：打开自定义目录管理（原「管理自定义目录」按钮）" : target === "bookmarkInstall" ? "预览：打开 OmniTrigger Browser 扩展安装指南" : "预览：打开文本操作管理")}
        onOpenAll={() => setNotice("预览：打开主界面 · 设置 → 超级菜单")}
        style={settingsStyle} />}
      {category === "window" && windowLayout === "current" && <>
      <div className="wt-purpose">单击切换窗口 · 悬停管理窗口 · 右键查看信息</div>
      <div className="wt-menu wt-window-list" role="menu" aria-label="固定样例窗口" onPointerEnter={cancelClose} onPointerLeave={leaveMenus}>
        <div className="wt-menu-heading">窗口<span>{windows.length}</span></div>
        {windows.map((sample) => <button type="button" key={sample.id} role="menuitem" className={`wt-row${submenu?.id === sample.id ? " is-selected" : ""}`} data-window-option={sample.id}
          aria-label={`切换到窗口：${sample.title}`} aria-haspopup="menu" aria-expanded={submenu?.id === sample.id} title={sample.title}
          ref={(element) => { if (element) rowRefs.current.set(sample.id, element); else rowRefs.current.delete(sample.id); }}
          onPointerEnter={() => openMenu(sample.id, "manage", true)} onMouseDown={(event) => event.preventDefault()} onClick={(event) => { if (event.detail <= 1) activateWindow(sample); }}
          onContextMenu={(event) => { event.preventDefault(); openMenu(sample.id, "info"); }}>
          <NextIcon name={appIcon(sample.kind)} size={14} /><span className="wt-window-title">{sample.title}</span>{sample.id === TRIGGER_WINDOW && <span className="wt-current">当前</span>}{sample.topmost && <NextIcon name="pin" size={11} />}<span aria-hidden onClick={(event) => { event.stopPropagation(); openMenu(sample.id, "manage"); }}><NextIcon name="chevron-right" size={12} /></span>
        </button>)}
        {!windows.length && <div className="wt-menu-empty">没有可用窗口</div>}
      </div>
      {selected && submenu && <div className="wt-menu wt-submenu" role="menu" aria-label={submenu.mode === "info" ? "窗口信息" : "窗口管理"}
        style={{ left: childX, top: childY, width: childWidth }} onPointerEnter={cancelClose} onPointerLeave={leaveMenus} onPointerDown={(event) => event.stopPropagation()} onContextMenu={(event) => event.preventDefault()}>
        <div className="wt-menu-heading">{submenu.mode === "info" ? "窗口信息" : "窗口管理"}<span>{submenu.mode === "info" ? "点击复制" : selected.processName}</span></div>
        {submenu.mode === "info" ? <>
          {infoFields(selected).map(([label, value]) => <button type="button" role="menuitem" key={label} className="wt-row wt-info-row" title={`${label}：${value}`} aria-label={`复制${label}：${value}`} onMouseDown={(event) => event.preventDefault()} onClick={() => copy(label, value)}><span className="wt-field-label">{label}</span><span className="wt-field-value">{value}</span></button>)}
          <div className="wt-separator" /><button type="button" role="menuitem" className="wt-row" onMouseDown={(event) => event.preventDefault()} onClick={() => copy("全部信息", infoFields(selected).map(([label, value]) => `${label}：${value}`).join("；"))}><NextIcon name="copy" size={14} /><span>复制全部信息</span></button>
          <div className="wt-separator" />
          <button type="button" role="menuitem" className="wt-row" onMouseDown={(event) => event.preventDefault()} onClick={() => setNotice(`预览：打开进程所在文件夹 · ${selected.processPath}`)}><NextIcon name="folder-open" size={14} /><span>打开进程所在文件夹</span></button>
          <button type="button" role="menuitem" className="wt-row" onMouseDown={(event) => event.preventDefault()} onClick={() => { setWindows((old) => old.filter((sample) => sample.className !== selected.className)); setSubmenu(null); setNotice(`预览：已关闭所有 ${selected.className} 窗口`); }}><NextIcon name="close" size={14} /><span>关闭所有 {selected.className} 窗口</span></button>
          <button type="button" role="menuitem" className="wt-row wt-danger" onMouseDown={(event) => event.preventDefault()} onClick={() => { setConfirmProcess(selected); setSubmenu(null); }}><span className="wt-glyph">×</span><span>结束所有 {selected.processName} 进程…</span></button>
        </> : <>
          <button type="button" role="menuitemcheckbox" aria-checked={selected.topmost} className="wt-row" onMouseDown={(event) => event.preventDefault()} onClick={() => updateSelected({ topmost: !selected.topmost }, selected.topmost ? "预览：已取消置顶" : "预览：已置顶")}><NextIcon name="pin" size={14} /><span>{selected.topmost ? "取消置顶" : "置顶"}</span><span className="wt-spacer" />{selected.topmost && <span aria-hidden>✓</span>}</button>
          <button type="button" role="menuitem" className="wt-row" onMouseDown={(event) => event.preventDefault()} onClick={() => updateSelected({ minimized: !selected.minimized, maximized: false }, "预览：窗口状态已更新")}><span className="wt-glyph">―</span><span>{selected.minimized ? "还原窗口" : "最小化"}</span></button>
          <button type="button" role="menuitem" className="wt-row" onMouseDown={(event) => event.preventDefault()} onClick={() => updateSelected({ maximized: !selected.maximized, minimized: false }, "预览：窗口大小已更新")}><span className="wt-glyph">□</span><span>{selected.maximized ? "还原大小" : "最大化"}</span></button>
          <button type="button" role="menuitem" className="wt-row" onMouseDown={(event) => event.preventDefault()} onClick={() => updateSelected({ centered: true }, "预览：已将窗口居中")}><span className="wt-glyph">⊡</span><span>居中</span></button>
          <button type="button" role="menuitemcheckbox" aria-checked={Boolean(selected.penetrate)} disabled={selected.processName === "explorer.exe"} className="wt-row" onMouseDown={(event) => event.preventDefault()} onClick={() => updateSelected({ penetrate: !selected.penetrate }, selected.penetrate ? "预览：已关闭鼠标穿透" : "预览：已开启鼠标穿透")}><span className="wt-glyph">↗</span><span>鼠标穿透</span><span className="wt-spacer" />{selected.penetrate && <span aria-hidden>✓</span>}</button>
          <div className="wt-opacity"><label htmlFor="wt-opacity">不透明度</label><input id="wt-opacity" type="range" min={10} max={100} value={selected.opacity} onChange={(event) => updateSelected({ opacity: Number(event.target.value) }, `预览：不透明度 ${event.target.value}%`)} /><output htmlFor="wt-opacity">{selected.opacity}%</output></div>
          <div className="wt-separator" />
          <button type="button" role="menuitem" className="wt-row" onMouseDown={(event) => event.preventDefault()} onClick={() => { setWindows((old) => old.filter((sample) => sample.id !== selected.id)); setSubmenu(null); setNotice(`预览：已关闭「${selected.title}」`); }}><NextIcon name="close" size={14} /><span>关闭窗口</span></button>
          <button type="button" role="menuitem" className="wt-row wt-danger" onMouseDown={(event) => event.preventDefault()} onClick={() => { setConfirmProcess(selected); setSubmenu(null); }}><span className="wt-glyph">×</span><span>结束进程…</span></button>
        </>}
      </div>}
      </>}
      {category === "clipboard" && <GpuiAlignmentClipboardHubStage key={clipEpoch} layout={clipLayout} state={clipState} keyHandler={clipKeys} stageSize={size}
        onNotice={setNotice} onDismiss={() => setDismissed(true)} />}
    </>}
    {fileLayout === "line" && <GpuiAlignmentFileMenuLine visible={!dismissed && category === "file"} settings={menuSettings} target={fileTarget} stageSize={size}
      keyHandler={fileKeys} onNotice={setNotice} />}
    {(fileLayout === "next" || fileLayout === "toggle") && <GpuiAlignmentFileMenuNext key={fileLayout} visible={!dismissed && category === "file"} settings={menuSettings} target={fileTarget} stageSize={size}
      keyHandler={fileKeys} onNotice={setNotice} onDismiss={dismissBrowserMenu} toggle={fileLayout === "toggle"} hintAt={fileHintAt} />}
    {fileLayout === "pin" && <GpuiAlignmentFileMenuPin visible={!dismissed && category === "file"} settings={menuSettings} target={fileTarget} stageSize={size}
      keyHandler={fileKeys} onNotice={setNotice} onDismiss={dismissBrowserMenu} hintAt={fileHintAt} />}
    {fileLayout === "tree" && <GpuiAlignmentFileMenuTree visible={!dismissed && category === "file"} settings={menuSettings} target={fileTarget} stageSize={size}
      keyHandler={fileKeys} onNotice={setNotice} onDismiss={dismissBrowserMenu} hintAt={fileHintAt} />}
    {fileBrowserLayout && <div className="wt-file-browser wt-file-workspace" ref={browserRef} hidden={!fileBrowserVisible} aria-hidden={!fileBrowserVisible}
      style={{ "--wt-panel-min-width": `${tokens.fileBrowserProposal.minPanelWidth}px`, "--wt-panel-header-height": `${tokens.fileBrowserProposal.panelHeaderHeight}px` } as CSSProperties}>
      <div className="wt-file-workspace-toolbar"><span>文件浏览<span>{browserPanels.length} 个面板</span></span><div className="wt-file-window-switcher" role="group" aria-label="切换浏览面板">{browserPanels.map((panel) => <button type="button" key={panel.id} aria-label={`切换到面板 ${panel.number}`} aria-pressed={activeBrowserPanel === panel.id} onMouseDown={(event) => event.preventDefault()} onClick={() => activateBrowserPanel(panel.id)}>面板{panel.number}</button>)}</div><button type="button" onMouseDown={(event) => event.preventDefault()} onClick={() => addBrowserPanel()}><NextIcon name="plus" size={13} />新面板</button></div>
      <div className={`wt-file-panels${interacting ? ` is-${interacting}` : ""}`} ref={workspaceRef} aria-label="文件浏览工作区">
        {browserPanels.map((panel) => <section key={panel.id} className={`wt-file-panel${activeBrowserPanel === panel.id ? " is-active" : ""}`} aria-label={`面板 ${panel.number}：${panelLocationName(panel.path)}`} data-panel-id={panel.id}
          style={{ left: panel.frame.left, top: panel.frame.top, width: panel.frame.width, height: panel.frame.height, zIndex: panel.stack }}
          ref={(element) => { if (element) panelElements.current.set(panel.id, element); else panelElements.current.delete(panel.id); }}
          onPointerDownCapture={(event) => { if (!(event.target instanceof HTMLElement && event.target.closest("[data-panel-close]"))) activateBrowserPanel(panel.id); }}
          onFocusCapture={() => activateBrowserPanel(panel.id)}>
          <div className="wt-file-panel-caption" onPointerDown={(event) => beginPanelGesture(event, panel, "move")} onPointerMove={movePanelGesture} onPointerUp={finishPanelGesture} onPointerCancel={finishPanelGesture} onLostPointerCapture={finishPanelGesture}><button type="button" className="wt-file-panel-title" title={panel.path || "主页"} onMouseDown={(event) => event.preventDefault()} onClick={() => activateBrowserPanel(panel.id)}><NextIcon name="folder-open" size={14} /><span>面板{panel.number} · {panelLocationName(panel.path)}</span></button><button type="button" data-panel-close aria-label={`关闭面板 ${panel.number}`} title="关闭此面板" onMouseDown={(event) => event.preventDefault()} onClick={() => closeBrowserPanel(panel.id)}><NextIcon name="close" size={13} /></button></div>
          <div className="wt-file-panel-body"><GpuiAlignmentFileExplorerStage presentation="menu" initialLocation={panel.initialLocation} openRequest={panel.openRequest}
            onLocationChange={(path) => updatePanelLocation(panel.id, path)} onOpenInNewPanel={addBrowserPanel}
            onDismiss={() => { if (settingsOpen) toggleSettings(false); else dismissBrowserMenu(); }} /></div>
          <button type="button" className="wt-file-panel-resize" aria-label={`调整面板 ${panel.number} 大小`} title="拖动调整大小" onPointerDown={(event) => beginPanelGesture(event, panel, "resize")} onPointerMove={movePanelGesture} onPointerUp={finishPanelGesture} onPointerCancel={finishPanelGesture} onLostPointerCapture={finishPanelGesture}
            onKeyDown={(event) => {
              if (!["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"].includes(event.key) || event.ctrlKey || event.altKey || event.metaKey) return;
              event.preventDefault(); event.stopPropagation();
              const step = event.shiftKey ? 32 : 16;
              const frame = resizePanel(panel.frame, panel.frame.width + (event.key === "ArrowRight" ? step : event.key === "ArrowLeft" ? -step : 0), panel.frame.height + (event.key === "ArrowDown" ? step : event.key === "ArrowUp" ? -step : 0), workspaceSize.current);
              setBrowserPanels((old) => old.map((item) => item.id === panel.id ? { ...item, frame } : item));
            }}><span aria-hidden /></button>
        </section>)}
        {!browserPanels.length && <div className="wt-file-panels-empty"><NextIcon name="folder-open" size={30} /><p>所有浏览面板已关闭</p><button type="button" onClick={() => addBrowserPanel("")}><NextIcon name="plus" size={14} />新建浏览面板</button></div>}
      </div>
    </div>}
    <footer className="wt-footer"><p role="status" aria-live="polite" title={notice}>{notice || (category === "window" && windowLayout === "next" ? "↑↓ 选择 · → 操作 · Shift+F10 信息 · 固定样例" : "分类栏可滚轮切换 · 固定样例")}</p>{fileBrowserLayout && <div className="wt-file-preview-controls" role="group" aria-label="文件整合预览控制">
        <span>预览控制</span><button type="button" onClick={() => { if (dismissed) { setDismissed(false); setNotice(""); } else dismissBrowserMenu(); }}>{dismissed ? "重新打开" : "收起"}</button>
        <button type="button" onClick={tryMenuFolder}>试用菜单目录：项目</button>
      </div>}{category === "file" && <div className="wt-switches">
        {fileFlow && <div className="ch-layout-switch" role="radiogroup" aria-label="预览目标窗口" title="超级菜单打开时的目标窗口，决定单击目录去哪里">
          {FILE_MENU_TARGETS.map((item) => <button type="button" role="radio" key={item.id} aria-checked={fileTarget === item.id} className={fileTarget === item.id ? "is-active" : ""}
            onClick={() => { setFileTarget(item.id); setStageParam("fileTarget", item.id === "dialog" ? null : item.id); }}>{item.label}</button>)}
        </div>}
        <div className="ch-layout-switch" role="radiogroup" aria-label="文件菜单方案">
          {/* Superseded layouts stay reachable by URL but leave the switch to the proposals. */}
          {FILE_LAYOUTS.filter((value) => FILE_FLOW_LAYOUTS.includes(value) || value === fileLayout).map((value) => <button type="button" role="radio" key={value} aria-checked={fileLayout === value} className={fileLayout === value ? "is-active" : ""}
            onClick={() => { setFileLayout(value); setStageParam("fileLayout", value === DEFAULT_FILE_LAYOUT ? null : value); setNotice(""); }}>{FILE_LAYOUT_LABELS[value]}</button>)}
        </div>
      </div>}{category === "clipboard" && <div className="ch-layout-switch" role="radiogroup" aria-label="剪贴板布局提案">
        {(["panel", "menu"] as const).map((value) => <button type="button" role="radio" key={value} aria-checked={clipLayout === value} className={clipLayout === value ? "is-active" : ""}
          onClick={() => { setClipLayout(value); const next = new URL(window.location.href); next.searchParams.set("clipLayout", value); window.history.replaceState(null, "", next); }}>{value === "panel" ? "A 双栏" : "B 级联"}</button>)}
      </div>}{category === "window" && <div className="wt-switches">
        <div className="ch-layout-switch" role="radiogroup" aria-label="窗口菜单方案">
          {(["next", "current"] as const).map((value) => <button type="button" role="radio" key={value} aria-checked={windowLayout === value} className={windowLayout === value ? "is-active" : ""}
            onClick={() => { setWindowLayout(value); setStageParam("windowLayout", value === "current" ? value : null); }}>{value === "next" ? "新提案" : "现行"}</button>)}
        </div>
      </div>}<div className="ch-layout-switch" role="radiogroup" aria-label="分类栏位置" title="分类栏与设置按钮的位置">
        {([["strip", "分类栏随菜单"], ["top", "顶栏·当前"]] as const).map(([value, label]) => <button type="button" role="radio" key={value} aria-checked={menuBar === value} className={menuBar === value ? "is-active" : ""}
          onClick={() => { setMenuBar(value); setStageParam("menuBar", value === "top" ? value : null); }}>{label}</button>)}
      </div><span>Esc 收起</span>
      <button type="button" className="wt-icon-button" aria-label="恢复窗口固定样例" title="恢复固定样例" onClick={reset}><NextIcon name="refresh" size={14} /></button>
      <button type="button" className="wt-icon-button" aria-label="收起窗口菜单预览" title="收起" onClick={() => { setDismissed(true); setSubmenu(null); }}><NextIcon name="close" size={14} /></button>
    </footer>
    {confirmProcess && <div className="wt-confirm-layer"><div className="wt-confirm" role="alertdialog" aria-modal="true" aria-labelledby="wt-confirm-title"><h3 id="wt-confirm-title">结束 {confirmProcess.processName}？</h3><p>进程 {confirmProcess.processId} 的 {processWindows.length} 个样例窗口将一起关闭。</p><div><button type="button" onClick={() => setConfirmProcess(null)}>取消</button><button type="button" className="wt-danger" onClick={() => { setWindows((old) => old.filter((sample) => sample.processId !== confirmProcess.processId)); setNotice(`预览：已结束 ${confirmProcess.processName}`); setConfirmProcess(null); }}>结束进程</button></div></div></div>}
  </section>;
}

/** Static rows for categories without a full stage design; they follow the live settings. */
function SampleMenu({ category, settings, stageHeight }: { category: "file" | "favor" | "bookmarks" | "text"; settings: SuperMenuSettings; stageHeight: number }): JSX.Element {
  type Row = [NextIconName, string] | null;
  const r = (icon: NextIconName, label: string): Row => [icon, label];
  const rows: Row[] = {
    file: [r("plus", "添加目录…"), r("folder-open", "添加已打开的文件夹…"), null,
      ...(settings.expandOpenedFolder ? [r("folder-open", "clip"), r("folder-open", "下载")] : [r("folder-open", "打开的文件夹")]), null,
      r("folder-closed", "项目资料"), r("folder-closed", "设计稿"), r("folder-closed", "工具"), null,
      r("desktop", "本地磁盘 (C:)"), r("desktop", "数据 (D:)"), null, r("list", "最近使用的文件")],
    favor: [...(settings.showAdderMenuItem ? [r("plus", "添加选中")] : []),
      ...(settings.showWindowMenuItem ? (settings.expandWindowMenu ? [r("all", "super_menu.rs — Visual Studio Code"), r("all", "GPUI 文档 - Microsoft Edge")] : [r("all", "窗口管理")]) : []),
      ...(settings.showBookMarksMenu ? [r("list", "浏览器书签")] : []), null,
      r("star", "常用网站"), r("star", "工作文档"), r("star", "工具链接")],
    // One source at a time; empty roots such as Mobile favorites are hidden,
    // and a level holding a single folder shows that folder's items instead
    // (Profile 1 has only 书签栏, so its links sit in the root column).
    bookmarks: ({
      "msedge/Default": [r("folder-closed", "收藏夹栏"), r("folder-closed", "其他收藏夹")],
      "chrome/Default": [r("folder-closed", "书签栏"), r("folder-closed", "其他书签"), r("folder-closed", "移动设备书签")],
      "chrome/Profile 1": [r("link", "GPUI 文档"), r("link", "Rust 标准库"), r("link", "GitHub")]
    } as Record<string, Row[]>)[settings.bookmarkSource] ?? [],
    text: [r("text", "去除多余空行"), r("text", "转为大写"), r("text", "添加引号"), r("text", "插入日期")]
  }[category];
  return <div className="sms-sample" role="menu" aria-label="样例菜单" style={{ left: 12, top: 116, width: settings.menuMaxWidth, maxHeight: stageHeight - 116 - 46, fontSize: settings.menuFontSize }}>
    {rows.map((row, index) => row ? <div key={index} className="sms-sample-row" style={{ minHeight: Math.max(28, settings.menuFontSize * 1.25 + 10) }}>
      <NextIcon name={row[0]} size={14} /><span>{row[1]}</span></div> : <div key={index} className="sms-sample-sep" />)}
  </div>;
}
