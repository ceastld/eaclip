import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { createPortal } from "react-dom";
import { NextIcon, type NextIconName } from "./GpuiAlignmentNextStage";
import { GPUI_LAN_PAIRED_PEER_SAMPLES, type GpuiLanPeerSample } from "./gpuiLanPeerSamples";
import "./GpuiHistoryContextMenuPreview.css";

export type HistoryMenuActionKey = "paste" | "copy-only" | "favorite" | "pin-toggle" | "delete"
  | "paste-plain-text" | "reverse-paste" | "fifo-paste" | "reveal-file" | "reveal-folder"
  | "edit" | "lan-share" | "split-lines" | "split-files" | "copy-as-gif" | "distinct";
export type HistoryMenuPreviewItem = {
  id: string; title: string; kind: "text" | "file" | "image"; kindLabel: string;
  icon: NextIconName; pinned: boolean; fileCount?: number; multiline?: boolean;
};
export type HistoryMenuPeer = GpuiLanPeerSample;
type Action = {
  key: HistoryMenuActionKey; label: string; icon: NextIconName;
  hint?: string; shortcut?: string; scope?: string; danger?: boolean; checked?: boolean | "mixed";
};
type Props = {
  point: { x: number; y: number };
  items: HistoryMenuPreviewItem[];
  container: HTMLElement;
  onDismiss: (restoreFocus: boolean) => void;
  onAction: (key: HistoryMenuActionKey, peer?: HistoryMenuPeer) => void;
};

/** Fixed sample presentation only. No host, clipboard, file or LAN calls. */
export function GpuiHistoryContextMenuPreview({ point, items, container, onDismiss, onAction }: Props): JSX.Element {
  const menuRef = useRef<HTMLDivElement>(null);
  const lanRowRef = useRef<HTMLDivElement>(null);
  const lanArrowRef = useRef<HTMLButtonElement>(null);
  const devicesRef = useRef<HTMLDivElement>(null);
  const [devicesOpen, setDevicesOpen] = useState(false);
  const devicesOpenRef = useRef(false);
  const deviceOpenTimer = useRef<number>();
  const deviceCloseTimer = useRef<number>();
  const peers = GPUI_LAN_PAIRED_PEER_SAMPLES.filter((peer) => peer.paired);
  // Parent callbacks may change while the same menu session is being rendered.
  const callbacks = useRef({ onDismiss, onAction });
  callbacks.current = { onDismiss, onAction };
  const single = items.length === 1;
  const first = items[0];
  const hasText = items.some((item) => item.kind === "text");
  const allPinned = items.every((item) => item.pinned);
  const anyPinned = items.some((item) => item.pinned);
  const primary: Action[] = [
    { key: "paste", label: "粘贴", icon: "paste", hint: single ? "粘贴此条内容" : `按选择顺序粘贴 ${items.length} 项` },
    { key: "copy-only", label: "复制", icon: "copy", hint: `复制${single ? "此条内容" : `选中的 ${items.length} 项`}`, shortcut: "Ctrl+C" },
    { key: "favorite", label: "收藏", icon: "star", hint: "选择收藏文件夹" },
    { key: "pin-toggle", label: allPinned ? "取消置顶" : anyPinned ? "切换置顶" : "置顶", icon: "pin-top",
      hint: single ? "切换此条内容的置顶状态" : "分别切换每一项的置顶状态", shortcut: "Ctrl+P", checked: allPinned ? true : anyPinned ? "mixed" : false },
    { key: "delete", label: "删除", icon: "delete", hint: `删除${single ? "此条记录" : `选中的 ${items.length} 项`}`, shortcut: "Delete", danger: true }
  ];
  const paste: Action[] = [
    // The current native "normalized" action aliases plain text; the proposal
    // presents that one capability once, and hides it for non-text payloads.
    ...(hasText ? [{ key: "paste-plain-text" as const, label: "纯文本粘贴", icon: "text" as const,
      hint: items.some((item) => item.kind !== "text") ? "仅粘贴所选项中的文本内容" : "去掉格式后粘贴" }] : []),
    ...(!single ? [{ key: "reverse-paste" as const, label: "逆序粘贴", icon: "sort" as const, hint: "反转选中顺序后粘贴" }] : []),
    { key: "fifo-paste", label: "连续粘贴…", icon: "list", hint: "打开连续粘贴" }
  ];
  // Native reveal currently targets ids.first(), not all items or the first
  // file found later in a mixed selection. Keep that scope visible.
  const location: Action[] = first.kind === "file" || first.kind === "image" ? [
    { key: "reveal-file", label: "定位文件", icon: "file", scope: single ? undefined : "首项", hint: single ? "在资源管理器中定位文件" : "定位选中顺序中首项的文件" },
    { key: "reveal-folder", label: "定位文件夹", icon: "folder-open", scope: single ? undefined : "首项", hint: single ? "打开文件所在文件夹" : "定位选中顺序中首项的文件夹" }
  ] : [];
  const rows: Action[] = [
    ...(single ? [{ key: "edit" as const, label: "编辑内容", icon: "edit" as const }] : []),
    { key: "lan-share", label: "发送到局域网", icon: "desktop", scope: "全部", hint: "单击发送到所有已配对设备" },
    ...(single && first.kind === "image" ? [{ key: "copy-as-gif" as const, label: "复制为 GIF", icon: "image" as const }] : []),
    ...(single && first.multiline ? [{ key: "split-lines" as const, label: "按行拆分", icon: "list" as const }] : []),
    ...(single && (first.fileCount ?? 0) > 1 ? [{ key: "split-files" as const, label: "按文件拆分", icon: "file" as const }] : [])
  ];
  const globalAction: Action = { key: "distinct", label: "去除重复", icon: "filter", scope: "全部历史", hint: "整理全部历史中的重复记录" };
  const actions = [...primary, ...paste, ...location, ...rows, globalAction];
  const clearDeviceTimers = () => {
    window.clearTimeout(deviceOpenTimer.current); window.clearTimeout(deviceCloseTimer.current);
    deviceOpenTimer.current = undefined; deviceCloseTimer.current = undefined;
  };
  const openDevices = (keyboard = false) => {
    clearDeviceTimers(); devicesOpenRef.current = true; setDevicesOpen(true);
    if (keyboard) requestAnimationFrame(() => devicesRef.current?.querySelector<HTMLButtonElement>("[data-lan-target]")?.focus({ preventScroll: true }));
  };
  const closeDevices = (restoreFocus = false) => {
    const focusInside = devicesRef.current?.contains(document.activeElement);
    clearDeviceTimers(); devicesOpenRef.current = false; setDevicesOpen(false);
    if (restoreFocus || focusInside) lanArrowRef.current?.focus({ preventScroll: true });
  };
  const leaveDevices = (next: EventTarget | null) => {
    if (next instanceof Node && (lanRowRef.current?.contains(next) || devicesRef.current?.contains(next))) return;
    window.clearTimeout(deviceOpenTimer.current); deviceOpenTimer.current = undefined;
    if (!devicesOpenRef.current || deviceCloseTimer.current != null) return;
    deviceCloseTimer.current = window.setTimeout(() => closeDevices(), 360);
  };

  useLayoutEffect(() => {
    const menu = menuRef.current;
    if (!menu) return;
    // This isolated preview uses the browser viewport as the native work area;
    // the whole card moves before height is capped. It may leave the main stage.
    const place = () => {
      const rect = menu.getBoundingClientRect(), margin = 8;
      menu.style.left = `${Math.max(margin, Math.min(point.x, window.innerWidth - rect.width - margin))}px`;
      menu.style.top = `${Math.max(margin, Math.min(point.y, window.innerHeight - rect.height - margin))}px`;
    };
    place();
    // Re-measure after late font/style layout; the viewport cap itself belongs
    // to CSS so a later render cannot leave a tall menu outside the work area.
    const observer = new ResizeObserver(place);
    observer.observe(menu);
    menu.querySelector<HTMLButtonElement>("[data-history-menu-action]")?.focus({ preventScroll: true });
    return () => observer.disconnect();
  }, [point.x, point.y]);
  useLayoutEffect(() => {
    if (!devicesOpen || !devicesRef.current || !lanRowRef.current) return;
    const submenu = devicesRef.current;
    const place = () => {
      const row = lanRowRef.current!.getBoundingClientRect(), bounds = submenu.getBoundingClientRect();
      const right = window.innerWidth - row.right - 8, left = row.left - 8;
      const direction = right >= bounds.width + 4 || right >= left ? 1 : -1;
      const x = direction === 1 ? row.right + 4 : row.left - bounds.width - 4;
      submenu.style.left = `${Math.max(8, Math.min(x, window.innerWidth - bounds.width - 8))}px`;
      submenu.style.top = `${Math.max(8, Math.min(row.top, window.innerHeight - bounds.height - 8))}px`;
      submenu.dataset.direction = direction === 1 ? "right" : "left";
    };
    place();
    const observer = new ResizeObserver(place); observer.observe(submenu); observer.observe(lanRowRef.current);
    return () => observer.disconnect();
  }, [devicesOpen]);
  useEffect(() => {
    const outside = (event: PointerEvent) => {
      if (event.target instanceof Node && !menuRef.current?.contains(event.target) && !devicesRef.current?.contains(event.target)) callbacks.current.onDismiss(false);
    };
    const keyboard = (event: globalThis.KeyboardEvent) => {
      if ((event.key === "Escape" || event.key === "Tab") && !event.isComposing) {
        event.preventDefault(); event.stopPropagation();
        if (event.key === "Escape" && devicesOpenRef.current) closeDevices(true);
        else callbacks.current.onDismiss(true);
      }
    };
    const close = () => callbacks.current.onDismiss(false);
    const scroll = (event: Event) => {
      if (event.target instanceof Node && menuRef.current?.contains(event.target)) { closeDevices(); return; }
      if (event.target instanceof Node && devicesRef.current?.contains(event.target)) return;
      close();
    };
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("keydown", keyboard, true);
    document.addEventListener("scroll", scroll, true);
    window.addEventListener("blur", close);
    window.addEventListener("resize", close);
    return () => {
      clearDeviceTimers();
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("keydown", keyboard, true);
      document.removeEventListener("scroll", scroll, true);
      window.removeEventListener("blur", close);
      window.removeEventListener("resize", close);
    };
  }, []);
  const keys = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === "ArrowRight" && lanRowRef.current?.contains(document.activeElement)) {
      event.preventDefault(); event.stopPropagation(); openDevices(true); return;
    }
    const shortcut = actions.find((action) => action.shortcut && (
      (event.ctrlKey && !event.altKey && !event.shiftKey && action.shortcut.toLowerCase() === `ctrl+${event.key.toLowerCase()}`)
      || (!event.ctrlKey && !event.altKey && !event.shiftKey && action.shortcut === event.key)));
    if (shortcut) { event.preventDefault(); event.stopPropagation(); callbacks.current.onAction(shortcut.key); return; }
    if (!["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
    event.preventDefault(); event.stopPropagation();
    const buttons = Array.from(menuRef.current?.querySelectorAll<HTMLButtonElement>("[data-history-menu-action]") ?? []);
    const index = buttons.indexOf(document.activeElement as HTMLButtonElement);
    const next = event.key === "Home" ? 0 : event.key === "End" ? buttons.length - 1
      : (index + (event.key === "ArrowUp" || event.key === "ArrowLeft" ? -1 : 1) + buttons.length) % buttons.length;
    buttons[next]?.focus({ preventScroll: true }); buttons[next]?.scrollIntoView({ block: "nearest" });
  };
  const deviceKeys = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === "ArrowLeft") { event.preventDefault(); event.stopPropagation(); closeDevices(true); return; }
    if (!["ArrowUp", "ArrowDown", "Home", "End"].includes(event.key)) return;
    event.preventDefault(); event.stopPropagation();
    const buttons = Array.from(devicesRef.current?.querySelectorAll<HTMLButtonElement>("[data-lan-target]") ?? []);
    const index = buttons.indexOf(document.activeElement as HTMLButtonElement);
    const next = event.key === "Home" ? 0 : event.key === "End" ? buttons.length - 1
      : (index + (event.key === "ArrowUp" ? -1 : 1) + buttons.length) % buttons.length;
    buttons[next]?.focus({ preventScroll: true }); buttons[next]?.scrollIntoView({ block: "nearest" });
  };
  const actionButton = (action: Action, layout: "primary" | "secondary" | "row") => <button key={action.key} type="button"
    className={`ghcm-action ghcm-${layout}${action.danger ? " is-danger" : ""}`}
    role={action.checked == null ? "menuitem" : "menuitemcheckbox"} aria-checked={action.checked}
    aria-label={action.scope ? `${action.label}（${action.scope}）` : layout === "primary" && action.hint ? `${action.label}，${action.hint}` : action.label} data-history-menu-action={action.key} tabIndex={-1}
    title={[action.label, action.shortcut, action.hint !== action.label ? action.hint : undefined].filter(Boolean).join(" · ")}
    onPointerEnter={() => { if (action.key !== "lan-share") leaveDevices(null); }}
    onPointerMove={(event) => event.currentTarget.focus({ preventScroll: true })}
    onClick={() => callbacks.current.onAction(action.key)}>
    <NextIcon name={action.icon} size={16} />{layout !== "primary" && <span className="ghcm-action-label">{action.label}</span>}
    {action.scope && <span className="ghcm-action-scope">{action.scope}</span>}
    {action.checked === true && <span className="ghcm-pinned-dot" aria-hidden="true" />}
  </button>;

  const lanRow = (action: Action) => <div key={action.key} ref={lanRowRef} className={`ghcm-lan-row${devicesOpen ? " is-expanded" : ""}`}
    onPointerEnter={() => { clearDeviceTimers(); deviceOpenTimer.current = window.setTimeout(() => openDevices(), 180); }}
    onPointerLeave={(event) => leaveDevices(event.relatedTarget)}>
    {actionButton(action, "row")}
    <button ref={lanArrowRef} type="button" className="ghcm-lan-expand" role="menuitem" aria-label="选择接收设备" aria-haspopup="menu"
      aria-expanded={devicesOpen} aria-controls="history-lan-device-menu" title="选择接收设备" tabIndex={-1}
      data-history-menu-action="lan-targets" onClick={() => openDevices(true)}><NextIcon name="chevron-right" size={14} /></button>
  </div>;

  return createPortal(<><div ref={menuRef} className="gpui-history-menu-surface gpui-history-context-preview" role="menu" aria-label={single ? `${first.kindLabel}条目菜单` : `已选 ${items.length} 项的菜单`}
    style={{ left: point.x, top: point.y }} onKeyDown={keys} onContextMenu={(event) => event.preventDefault()}>
    <div className="ghcm-context" role="presentation"><span className="ghcm-context-icon"><NextIcon name={single ? first.icon : "list"} size={16} /></span>
      <div className="ghcm-context-copy"><strong>{single ? first.kindLabel : `已选 ${items.length} 项`}</strong>
        <span title={items.map((item) => item.title).join("\n")}>{single ? first.title : "按选择顺序操作"}</span></div>
      <span className="ghcm-kind">{single ? "1 项" : [...new Set(items.map((item) => item.kindLabel))].join(" · ")}</span>
    </div>
    <div className="ghcm-primary-strip" role="group" aria-label="常用操作">{primary.map((action) => actionButton(action, "primary"))}</div>
    <div className="ghcm-section ghcm-secondary-grid" role="group" aria-label="粘贴方式">
      {paste.map((action) => actionButton(action, "secondary"))}</div>
    {location.length > 0 && <div className="ghcm-section ghcm-secondary-grid ghcm-location" role="group" aria-label={single ? "文件位置" : "文件位置（选中首项）"}>
      {location.map((action) => actionButton(action, "secondary"))}</div>}
    <div className="ghcm-rows" role="group" aria-label="内容操作">{rows.map((action) => action.key === "lan-share" ? lanRow(action) : actionButton(action, "row"))}</div>
    <div className="ghcm-global" role="group" aria-label="历史管理">{actionButton(globalAction, "row")}</div>
  </div>
    {devicesOpen && <div ref={devicesRef} id="history-lan-device-menu" className="gpui-history-menu-surface gpui-history-device-submenu" role="menu" aria-label="选择接收设备"
      onKeyDown={deviceKeys} onContextMenu={(event) => event.preventDefault()}
      onPointerEnter={clearDeviceTimers}
      onPointerLeave={(event) => leaveDevices(event.relatedTarget)}>
      <div className="ghcm-device-heading">发送到<span>{peers.length} 台已配对</span></div>
      <button type="button" className="ghcm-action ghcm-row ghcm-all-devices" role="menuitem" aria-label="发送到所有设备" tabIndex={-1} data-lan-target="all"
        onPointerMove={(event) => event.currentTarget.focus({ preventScroll: true })} onClick={() => callbacks.current.onAction("lan-share")}>
        <NextIcon name="all" /><span className="ghcm-action-label">所有设备</span></button>
      <div className="ghcm-device-list">{peers.map((peer) => <button key={peer.id} type="button" role="menuitem" className="ghcm-action ghcm-row ghcm-peer" tabIndex={-1}
        aria-label={`发送到${peer.name}${peer.online ? "" : "（离线，排队发送）"}`} data-lan-target={peer.id}
        title={peer.online ? `发送到「${peer.name}」` : `加入「${peer.name}」的发送队列，上线后自动发送`}
        onPointerMove={(event) => event.currentTarget.focus({ preventScroll: true })} onClick={() => callbacks.current.onAction("lan-share", peer)}>
        <NextIcon name={peer.kind} /><span className="ghcm-action-label">{peer.name}</span>
        <span className={`ghcm-peer-state${peer.online ? " is-online" : ""}`}>{peer.online ? "在线" : "离线·排队"}</span>
      </button>)}</div>
    </div>}
  </>, container);
}
