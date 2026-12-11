import { Fragment, useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type MutableRefObject, type PointerEvent as ReactPointerEvent } from "react";
import { NextIcon, type NextIconName } from "./GpuiAlignmentNextStage";
import { DriveIcon, HOME, directories, drives, errorMessages, joinPath, locationName, parentPath, type Drive } from "./GpuiAlignmentFileExplorerStage";
import { DEFAULT_CUSTOM, HOVER_CLOSE_MS, HOVER_OPEN_MS, OPENED, RECENT, TARGETS, cascadeItems, fileIcon, itemMeta, leaf, sortEntries, type FileMenuTarget, type MenuItem } from "./GpuiAlignmentFileMenuNext";
import type { SuperMenuSettings } from "./GpuiAlignmentSuperMenuSettings";
import "./GpuiAlignmentFileMenuLine.css";

// 2026-10-28 proposal D: the file menu hangs on a line hidden behind the top
// edge of the screen. Resting there shows a thin, click-through thread first;
// resting a moment longer drops the tags. The stage stands in for the screen
// and a sample target window. Fixed samples only; nothing touches the disk.

type Props = {
  visible: boolean;
  settings: SuperMenuSettings;
  target: FileMenuTarget;
  stageSize: { width: number; height: number };
  keyHandler: MutableRefObject<((event: KeyboardEvent<HTMLElement>) => boolean) | null>;
  onNotice: (message: string) => void;
};
type Mode = "hidden" | "peek" | "down";
type TagKind = "custom" | "opened" | "drive" | "opened-group" | "drive-group" | "recent";
type Tag = { key: string; kind: TagKind; label: string; path?: string; drive?: Drive; window?: string; count?: number };
type Slot = { left: number; width: number; bottom: number };
type Point = { x: number; y: number };
type Modifiers = { ctrlKey: boolean; metaKey: boolean };
type DragSource = { kind: "tag"; key: string; label: string; path?: string; removable: boolean }
  | { kind: "path"; path: string; label: string; folder: boolean; from: "sheet" | "desk" };
type Over = "line" | "off" | "desk" | null;
type Gesture = { source: DragSource; pointerId: number; element: HTMLElement; start: Point; active: boolean; startIndex: number };

const EDGE = 3;
const EDGE_SLACK = 28;   // preview only: past the stage's top still counts as the screen edge
const STILL_PX = 6;
const PEEK_MS = 200;
const DROP_MS = 260;
const PEEK_BAND = 30;
const RETRACT_MS = 320;
const CORD_Y = 12;
const SAG = 7;
const BAND_HEIGHT = 74;
const SHEET_WIDTH = 264;
const LOOSE_TOP = 16;
const MAX_PINS = 3;
const COMPACT_BELOW = 900;
const FOOTER = 34;
const SHORT_VERB: Record<FileMenuTarget, string> = { dialog: "定位", explorer: "转到", other: "打开" };
const DESK_HOME: Record<FileMenuTarget, string> = { dialog: "C:\\Users\\demo\\Documents", explorer: "C:\\Users\\demo\\Documents\\项目资料", other: "" };

function cordY(x: number, width: number, top = CORD_Y, sag = SAG): number {
  const t = Math.min(1, Math.max(0, x / Math.max(1, width)));
  return top + 4 * sag * t * (1 - t);
}
function cordPath(width: number, top = CORD_Y, sag = SAG): string { return `M0 ${top} Q${width / 2} ${top + sag * 2} ${width} ${top}`; }
function samePath(left: string, right: string): boolean { return left.toLowerCase() === right.toLowerCase(); }
function driveLetter(drive: Drive): string { return /\(([A-Z]:)\)/.exec(drive.name)?.[1] ?? drive.name; }
function driveItem(drive: Drive): MenuItem { return { key: `drive:${drive.path}`, icon: "desktop", label: drive.name, path: drive.path, folder: true, source: "drive", drive }; }
function folderMenuItem(path: string): MenuItem { return { key: `go:${path}`, icon: "folder-closed", label: locationName(path), path, folder: true }; }
function crumbsOf(path: string): string[] {
  const list: string[] = [];
  for (let at = path; at && at !== HOME && list.length < 8; at = parentPath(at)) list.unshift(at);
  return list;
}

/** Config separators become knots: opened folders, custom dirs, drives, recent files. */
function lineGroups(custom: readonly string[], compact: boolean, expandOpened: boolean): Tag[][] {
  return [
    compact || !expandOpened ? [{ key: "opened", kind: "opened-group", label: "已打开", count: OPENED.length }]
      : OPENED.map((item): Tag => ({ key: `opened:${item.path}`, kind: "opened", label: locationName(item.path), path: item.path, window: item.window })),
    custom.map((path): Tag => ({ key: `custom:${path}`, kind: "custom", label: locationName(path), path })),
    compact ? [{ key: "drives", kind: "drive-group", label: "磁盘", count: drives.length }]
      : drives.map((drive): Tag => ({ key: `drive:${drive.path}`, kind: "drive", label: driveLetter(drive), path: drive.path, drive })),
    [{ key: "recent", kind: "recent", label: "最近", count: RECENT.length }]
  ];
}
function sheetRoot(tag: Tag): MenuItem[] {
  if (tag.kind === "opened-group") return cascadeItems({ group: "opened" });
  if (tag.kind === "drive-group") return drives.map(driveItem);
  if (tag.kind === "recent") return cascadeItems({ group: "recent" });
  return cascadeItems({ path: tag.path });
}

/** A clothespin: on the line it holds a tag, on a sheet it is the pin toggle. */
function Peg({ closed = true, className }: { closed?: boolean; className: string }): JSX.Element {
  return <svg className={className} viewBox="0 0 12 20" aria-hidden>
    <rect x="2.4" y="0.6" width="3.2" height="18.8" rx="1.3" transform={closed ? undefined : "rotate(-9 6 9)"} />
    <rect x="6.4" y="0.6" width="3.2" height="18.8" rx="1.3" transform={closed ? undefined : "rotate(9 6 9)"} />
    <circle cx="6" cy="9" r="1.7" />
  </svg>;
}

export function GpuiAlignmentFileMenuLine({ visible, settings, target, stageSize, keyHandler, onNotice }: Props): JSX.Element {
  const [mode, setMode] = useState<Mode>("hidden");
  const [custom, setCustom] = useState<string[]>(() => [...DEFAULT_CUSTOM]);
  const [hover, setHover] = useState<string | null>(null);
  const [pins, setPins] = useState<string[]>([]);
  const [trails, setTrails] = useState<Record<string, string[]>>({});
  const [slots, setSlots] = useState<Record<string, Slot>>({});
  const [ghost, setGhost] = useState<(Point & { over: Over; insert?: number }) | null>(null);
  const [removed, setRemoved] = useState<{ path: string; index: number } | null>(null);
  const [flash, setFlash] = useState<string | null>(null);
  const [seen, setSeen] = useState(false);
  const [deskPath, setDeskPath] = useState(DESK_HOME[target]);
  const [deskPulse, setDeskPulse] = useState(0);
  const [deskSelected, setDeskSelected] = useState<string>();
  const layerRef = useRef<HTMLDivElement>(null);
  const bandRef = useRef<HTMLDivElement>(null);
  const edgeAnchor = useRef<Point>();
  const edgeTimer = useRef<ReturnType<typeof setTimeout>>();
  const hoverTimer = useRef<ReturnType<typeof setTimeout>>();
  const retractTimer = useRef<ReturnType<typeof setTimeout>>();
  const pointerInside = useRef(false);
  const gesture = useRef<Gesture>();
  const suppressClick = useRef(false);
  const live = useRef<{ move(event: PointerEvent): void; down(event: PointerEvent): void; up(event: PointerEvent): void; drop(): void; retract(): void; closeHover(): void }>();

  const width = stageSize.width;
  const compact = width < COMPACT_BELOW;
  const route = TARGETS[target];
  const clickBrowses = target !== "dialog" && settings.preferInternalBrowser;
  const groups = lineGroups(custom, compact, settings.expandOpenedFolder);
  const tags = groups.flat();
  const rowHeight = Math.max(28, Math.round(settings.menuFontSize * 1.25 + 10));
  const deskWidth = Math.min(720, width - 64);
  const desk = { left: Math.round((width - deskWidth) / 2), top: 64, width: deskWidth, height: Math.max(220, Math.min(480, stageSize.height - FOOTER - 64 - 46)) };
  const tray = { left: width - 196, top: BAND_HEIGHT + 16, width: 180, height: 46 };
  const sheetKeys = [...pins, ...(hover && !pins.includes(hover) ? [hover] : [])].filter((key) => tags.some((tag) => tag.key === key));
  const frames = placeSheets(sheetKeys);
  const dragging = gesture.current?.active ? gesture.current.source : undefined;

  useLayoutEffect(() => {
    // Offsets ignore the swing transforms and the band's drop translation.
    const band = bandRef.current;
    if (!band) return;
    const next: Record<string, Slot> = {};
    band.querySelectorAll<HTMLElement>("[data-fl-slot]").forEach((element) => {
      let left = 0;
      let top = 0;
      for (let node: HTMLElement | null = element; node && node !== band; node = node.offsetParent as HTMLElement | null) { left += node.offsetLeft; top += node.offsetTop; }
      next[element.dataset.flSlot!] = { left, width: element.offsetWidth, bottom: top + element.offsetHeight };
    });
    const keys = Object.keys(next);
    const same = keys.length === Object.keys(slots).length && keys.every((key) => slots[key]
      && Math.abs(slots[key].left - next[key].left) < 0.5 && Math.abs(slots[key].width - next[key].width) < 0.5 && Math.abs(slots[key].bottom - next[key].bottom) < 0.5);
    if (!same) setSlots(next);
  });
  useLayoutEffect(() => { bandRef.current?.toggleAttribute("inert", mode !== "down"); }, [mode]);
  useEffect(() => { setDeskPath(DESK_HOME[target]); setDeskSelected(undefined); }, [target]);
  useEffect(() => {
    if (!flash) return;
    const timer = setTimeout(() => setFlash(null), 900);
    return () => clearTimeout(timer);
  }, [flash]);
  useEffect(() => {
    if (!removed) return;
    const timer = setTimeout(() => setRemoved(null), 6000);
    return () => clearTimeout(timer);
  }, [removed]);
  useEffect(() => {
    if (mode !== "peek") return;
    const timer = setTimeout(() => live.current?.drop(), DROP_MS);
    return () => clearTimeout(timer);
  }, [mode]);
  useEffect(() => {
    if (visible) return;
    clearTimers(); setMode("hidden"); setHover(null); setGhost(null); gesture.current = undefined;
    if (layerRef.current?.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
  }, [visible]);
  useEffect(() => {
    const move = (event: PointerEvent) => live.current?.move(event);
    const down = (event: PointerEvent) => live.current?.down(event);
    const up = (event: PointerEvent) => live.current?.up(event);
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerdown", down, true);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
    return () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerdown", down, true);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
      clearTimers();
    };
  }, []);
  useEffect(() => {
    keyHandler.current = (event) => {
      if (!visible || (event.target instanceof Node && layerRef.current?.contains(event.target))) return false;
      if (event.key === "ArrowDown") { drop("key"); requestAnimationFrame(() => focusTag(0)); return true; }
      // The line has no "super menu" to dismiss: Esc only folds what is out.
      if (event.key === "Escape") { if (mode !== "hidden" || hover) retract(); else if (pins.length) { setPins([]); setTrails({}); } return true; }
      return false;
    };
    return () => { keyHandler.current = null; };
  });

  live.current = {
    move(event) {
      if (!visible) return;
      const point = local(event);
      if (!point) return;
      if (gesture.current) { moveGesture(event, point); return; }
      const inX = point.x >= 0 && point.x <= width;
      if (mode === "hidden") {
        // Rest, don't slide: running along browser tabs at the edge never reveals.
        if (!(inX && point.y <= EDGE && point.y >= -EDGE_SLACK)) { clearEdge(); return; }
        const anchor = edgeAnchor.current;
        if (anchor && Math.abs(point.x - anchor.x) <= STILL_PX) return;
        clearEdge();
        edgeAnchor.current = point;
        edgeTimer.current = setTimeout(() => { edgeAnchor.current = undefined; setMode("peek"); }, PEEK_MS);
      } else if (mode === "peek") {
        if (!(inX && point.y <= PEEK_BAND && point.y >= -EDGE_SLACK)) setMode("hidden");
      } else if (inZone(point)) {
        pointerInside.current = true;
        clearTimeout(retractTimer.current);
      } else if (pointerInside.current) {
        pointerInside.current = false;
        clearTimeout(retractTimer.current);
        retractTimer.current = setTimeout(() => live.current?.retract(), RETRACT_MS);
      }
    },
    down(event) {
      if (!visible) return;
      // The thread never takes a click: it goes to whatever is under it.
      if (mode === "peek") { setMode("hidden"); return; }
      if (mode !== "down" && !hover) return;
      const element = event.target instanceof Element ? event.target : null;
      if (element?.closest(".fl-band, .fl-sheet, [data-fl-drag]")) return;
      retract();
    },
    up(event) { endGesture(event); },
    drop() { drop("edge"); },
    retract() { retract(); },
    closeHover() { showHover(null); }
  };

  function local(event: { clientX: number; clientY: number }): Point | undefined {
    const layer = layerRef.current;
    const rect = layer?.getBoundingClientRect();
    if (!layer || !rect?.width) return undefined;
    const scale = layer.offsetWidth / rect.width;
    return { x: (event.clientX - rect.left) * scale, y: (event.clientY - rect.top) * scale };
  }
  function within(point: Point, box: { left: number; top: number; width: number; height: number }, margin = 0): boolean {
    return point.x >= box.left - margin && point.x <= box.left + box.width + margin && point.y >= box.top - margin && point.y <= box.top + box.height + margin;
  }
  function sheetBoxes(): { left: number; top: number; width: number; height: number }[] {
    return [...(layerRef.current?.querySelectorAll<HTMLElement>(".fl-sheet") ?? [])].map((sheet) => ({ left: sheet.offsetLeft, top: sheet.offsetTop, width: sheet.offsetWidth, height: sheet.offsetHeight }));
  }
  function inBand(point: Point): boolean { return point.x >= -8 && point.x <= width + 8 && point.y >= -EDGE_SLACK && point.y <= BAND_HEIGHT + 6; }
  function inZone(point: Point): boolean { return inBand(point) || sheetBoxes().some((box) => within(point, box, 10)); }
  function clearEdge(): void { clearTimeout(edgeTimer.current); edgeAnchor.current = undefined; }
  function clearTimers(): void { clearEdge(); clearTimeout(hoverTimer.current); clearTimeout(retractTimer.current); }

  function drop(by: "edge" | "key" | "drag"): void {
    clearEdge();
    clearTimeout(retractTimer.current);
    pointerInside.current = by !== "key";
    setMode("down");
    setSeen(true);
  }
  function retract(): void {
    clearTimers();
    pointerInside.current = false;
    setMode("hidden");
    showHover(null);
  }
  function resetTrail(key: string): void { setTrails(({ [key]: _, ...rest }) => rest); }
  /** Only one loose sheet at a time; a sheet that falls closed forgets its depth. */
  function showHover(key: string | null): void {
    clearTimeout(hoverTimer.current);
    if (hover && hover !== key && !pins.includes(hover)) resetTrail(hover);
    setHover(key);
  }
  function enterTag(tag: Tag): void {
    clearTimeout(hoverTimer.current);
    if (gesture.current?.active || mode !== "down") return;
    if (pins.includes(tag.key)) { if (hover) hoverTimer.current = setTimeout(() => live.current?.closeHover(), 90); return; }
    if (hover === tag.key) return;
    hoverTimer.current = setTimeout(() => showHover(tag.key), hover ? 90 : HOVER_OPEN_MS);
  }
  function leaveSoon(): void {
    clearTimeout(hoverTimer.current);
    if (hover) hoverTimer.current = setTimeout(() => live.current?.closeHover(), HOVER_CLOSE_MS);
  }
  function togglePin(key: string): void {
    clearTimeout(hoverTimer.current);
    if (pins.includes(key)) {
      setPins(pins.filter((other) => other !== key));
      // Unclipped while the line is down, it stays as the loose sheet until the pointer leaves.
      if (mode === "down") setHover(key); else resetTrail(key);
      return;
    }
    let next = [...pins, key];
    if (next.length > MAX_PINS) {
      const [oldest] = next;
      next = next.slice(1);
      resetTrail(oldest);
      onNotice(`预览：最多夹住 ${MAX_PINS} 张，已松开「${tags.find((tag) => tag.key === oldest)?.label ?? ""}」`);
    }
    setPins(next);
    if (hover === key) setHover(null);
  }
  function closeSheet(key: string): void {
    if (pins.includes(key)) setPins(pins.filter((other) => other !== key));
    if (hover === key) setHover(null);
    resetTrail(key);
  }
  function toggleSheet(key: string): void {
    if (pins.includes(key)) { closeSheet(key); return; }
    showHover(hover === key ? null : key);
  }
  function drill(key: string, path: string): void { setTrails((old) => ({ ...old, [key]: [...(old[key] ?? []), path] })); }
  function back(key: string, depth?: number): void {
    setTrails((old) => ({ ...old, [key]: (old[key] ?? []).slice(0, depth ?? Math.max(0, (old[key]?.length ?? 1) - 1)) }));
  }

  /** The confirmed routing; the sample window shows where a folder went. */
  function go(item: MenuItem, event: Modifiers): void {
    const keep = event.ctrlKey || event.metaKey;
    const tail = keep ? "；Ctrl：绳子保持落下" : "，绳子收起";
    if (item.file && item.path) onNotice(`预览：用默认应用打开「${leaf(item.path)}」${tail}`);
    else if (item.source === "opened" && item.path) onNotice(`预览：切换到已打开的「${locationName(item.path)}」窗口${tail}`);
    else if (item.path) {
      if (target !== "other") { setDeskPath(item.path); setDeskSelected(undefined); setDeskPulse((old) => old + 1); }
      onNotice(`预览：${route.verb}「${locationName(item.path)}」 · 目标 ${route.window}${tail}`);
    } else return;
    if (!keep) retract();
  }
  function tagItem(tag: Tag): MenuItem | undefined {
    if (!tag.path) return undefined;
    return { key: tag.key, icon: "folder-closed", label: tag.label, path: tag.path, folder: true, source: tag.kind === "opened" ? "opened" : tag.kind === "drive" ? "drive" : "custom" };
  }
  function activateTag(tag: Tag, event: Modifiers): void {
    if (suppressClick.current) return;
    const item = tagItem(tag);
    if (!item || (clickBrowses && !(event.ctrlKey || event.metaKey))) { toggleSheet(tag.key); return; }
    go(item, event);
  }
  function activateRow(key: string, item: MenuItem, event: Modifiers): void {
    if (suppressClick.current || item.disabled) return;
    if (item.folder && item.path && item.source !== "opened" && clickBrowses && !(event.ctrlKey || event.metaKey)) { drill(key, item.path); return; }
    go(item, event);
  }

  function hang(path: string, index: number): void {
    const existing = custom.find((other) => samePath(other, path));
    if (existing) { setFlash(`custom:${existing}`); onNotice(`预览：「${locationName(path)}」已经挂在绳上`); return; }
    setCustom((old) => [...old.slice(0, index), path, ...old.slice(index)]);
    setFlash(`custom:${path}`);
    setRemoved(null);
    onNotice(`预览：已把「${locationName(path)}」挂到绳上（写入文件菜单自定义目录）`);
  }
  function takeDown(path: string): void {
    const index = custom.findIndex((other) => samePath(other, path));
    if (index < 0) return;
    closeSheet(`custom:${path}`);
    setCustom((old) => old.filter((other) => !samePath(other, path)));
    setRemoved({ path, index });
    onNotice(`预览：已从绳上取下「${locationName(path)}」，6 秒内可撤销`);
  }
  function undoRemove(): void {
    if (!removed) return;
    setCustom((old) => [...old.slice(0, removed.index), removed.path, ...old.slice(removed.index)]);
    setFlash(`custom:${removed.path}`);
    setRemoved(null);
    onNotice(`预览：已把「${locationName(removed.path)}」挂回原位`);
  }

  /** Where a dragged folder would land among the custom tags. */
  function insertIndex(x: number, skip?: string): number {
    return custom.filter((path) => !(skip && samePath(path, skip))).filter((path) => {
      const slot = slots[`custom:${path}`];
      return slot && slot.left + slot.width / 2 < x;
    }).length;
  }
  function insertX(index: number): number {
    const before = custom[index - 1];
    const after = custom[index];
    const left = before ? slots[`custom:${before}`] : undefined;
    const right = after ? slots[`custom:${after}`] : undefined;
    if (left && right) return (left.left + left.width + right.left) / 2;
    if (left) return left.left + left.width + 6;
    return right ? right.left - 6 : 120;
  }
  function overOf(point: Point, source: DragSource): Over {
    if (mode === "down" && inBand(point)) return "line";
    if (source.kind === "tag" && source.removable && within(point, tray, 6)) return "off";
    if (within(point, desk) && !(source.kind === "path" && source.from === "desk") && !sheetBoxes().some((box) => within(point, box))) return "desk";
    return null;
  }
  function beginGesture(event: ReactPointerEvent<HTMLElement>, source: DragSource): void {
    if (event.button !== 0) return;
    const point = local(event);
    if (!point) return;
    const startIndex = source.kind === "tag" && source.path ? custom.findIndex((path) => samePath(path, source.path!)) : -1;
    gesture.current = { source, pointerId: event.pointerId, element: event.currentTarget, start: point, active: false, startIndex };
  }
  function moveGesture(event: PointerEvent, point: Point): void {
    const current = gesture.current!;
    if (current.pointerId !== event.pointerId) return;
    if (!current.active) {
      if (Math.hypot(point.x - current.start.x, point.y - current.start.y) < 5) return;
      current.active = true;
      try { current.element.setPointerCapture(current.pointerId); } catch { /* released already */ }
      clearTimeout(hoverTimer.current);
      clearTimeout(retractTimer.current);
      if (current.source.kind === "tag") showHover(null);
    }
    // Carrying a folder to the edge is a clear intent: drop at once, no dwell.
    if (mode !== "down" && point.y <= EDGE + 8) drop("drag");
    const { source } = current;
    const over = overOf(point, source);
    let insert: number | undefined;
    if (over === "line" && source.kind === "tag" && source.removable && source.path) {
      const index = insertIndex(point.x, source.path);
      const at = custom.findIndex((path) => samePath(path, source.path!));
      if (index !== at) setCustom((old) => { const rest = old.filter((path) => !samePath(path, source.path!)); return [...rest.slice(0, index), source.path!, ...rest.slice(index)]; });
    }
    if (over === "line" && source.kind === "path" && source.folder) insert = insertIndex(point.x);
    setGhost({ ...point, over, insert });
  }
  function endGesture(event: PointerEvent): void {
    const current = gesture.current;
    if (!current || current.pointerId !== event.pointerId) return;
    gesture.current = undefined;
    if (!current.active) return;
    // The click that follows this pointerup is dispatched before any timer runs.
    suppressClick.current = true;
    setTimeout(() => { suppressClick.current = false; });
    setGhost(null);
    const point = local(event);
    const over = point ? overOf(point, current.source) : null;
    const { source } = current;
    if (source.kind === "tag") {
      if (over === "off" && source.path) takeDown(source.path);
      else if (over === "desk" && source.path) deliver(source.path, source.label, true);
      else if (source.removable && source.path && custom.findIndex((path) => samePath(path, source.path!)) !== current.startIndex) onNotice(`预览：已调整「${source.label}」在绳上的位置`);
    } else if (over === "line" && point) {
      if (source.folder) hang(source.path, insertIndex(point.x));
      else onNotice("预览：绳上只挂文件夹；最近用过的文件会自己出现在「最近」");
    } else if (over === "desk") deliver(source.path, source.label, source.folder);
    if (mode === "down" && point && !inZone(point)) {
      pointerInside.current = false;
      retractTimer.current = setTimeout(() => live.current?.retract(), RETRACT_MS);
    }
  }
  function deliver(path: string, label: string, folder: boolean): void {
    if (!folder) { onNotice(`预览：把「${label}」拖进 ${route.window} · 发送副本，原文件留在原处`); return; }
    if (target !== "other") { setDeskPath(path); setDeskSelected(undefined); setDeskPulse((old) => old + 1); }
    onNotice(`预览：把「${label}」拖进 ${route.window} · ${route.verb}`);
  }

  function placeSheets(keys: string[]): Record<string, { left: number; top: number }> {
    const placed = keys.map((key) => {
      const slot = slots[key];
      const center = slot ? slot.left + slot.width / 2 : width / 2;
      return { key, left: Math.max(8, Math.min(center - SHEET_WIDTH / 2, width - SHEET_WIDTH - 8)), top: mode === "down" && slot ? slot.bottom + 10 : LOOSE_TOP };
    }).sort((left, right) => left.left - right.left);
    for (let index = 1; index < placed.length; index += 1) placed[index].left = Math.max(placed[index].left, placed[index - 1].left + SHEET_WIDTH + 8);
    for (let index = placed.length - 1; index >= 0; index -= 1) {
      const limit = index === placed.length - 1 ? width - SHEET_WIDTH - 8 : placed[index + 1].left - SHEET_WIDTH - 8;
      placed[index].left = Math.max(8, Math.min(placed[index].left, limit));
    }
    return Object.fromEntries(placed.map((frame) => [frame.key, frame]));
  }
  function sag(key: string): number {
    const slot = slots[key];
    return slot ? Math.round(cordY(slot.left + slot.width / 2, width) - CORD_Y) : 0;
  }

  function focusTag(index: number): void {
    const elements = [...(bandRef.current?.querySelectorAll<HTMLElement>("[data-fl-tag]") ?? [])];
    elements[(index + elements.length) % Math.max(1, elements.length)]?.focus({ preventScroll: true });
  }
  function focusTagKey(key: string): void { bandRef.current?.querySelector<HTMLElement>(`[data-fl-tag="${CSS.escape(key)}"]`)?.focus({ preventScroll: true }); }
  function focusSheetRow(key: string): void {
    const sheet = layerRef.current?.querySelector<HTMLElement>(`.fl-sheet[data-fl-sheet="${CSS.escape(key)}"]`);
    // An empty or unreadable folder has no enabled row; the sheet keeps the keys then.
    ([...(sheet?.querySelectorAll<HTMLButtonElement>("[data-fl-row]") ?? [])].find((row) => !row.disabled) ?? sheet)?.focus({ preventScroll: true });
  }
  function focusStage(): void { layerRef.current?.closest<HTMLElement>("[data-gpui-alignment-stage]")?.focus({ preventScroll: true }); }
  function tagKeys(event: KeyboardEvent<HTMLElement>, element: HTMLElement): boolean {
    const index = tags.findIndex((tag) => tag.key === element.dataset.flTag);
    const tag = tags[index];
    if (!tag) return false;
    if (event.key === "ArrowLeft" || event.key === "ArrowRight") { focusTag(index + (event.key === "ArrowRight" ? 1 : -1)); return true; }
    if (event.key === "Home" || event.key === "End") { focusTag(event.key === "Home" ? 0 : -1); return true; }
    if (event.key === "ArrowDown") {
      if (!pins.includes(tag.key)) showHover(tag.key);
      requestAnimationFrame(() => focusSheetRow(tag.key));
      return true;
    }
    if (event.key === "Enter") { activateTag(tag, event); return true; }
    if (event.key === " ") { togglePin(tag.key); return true; }
    if ((event.key === "Delete" || event.key === "Backspace") && tag.kind === "custom" && tag.path) {
      takeDown(tag.path); requestAnimationFrame(() => focusTag(Math.max(0, index - 1))); return true;
    }
    if (event.key === "Escape") { retract(); focusStage(); return true; }
    return false;
  }
  function rowKeys(event: KeyboardEvent<HTMLElement>, element: HTMLElement): boolean {
    const key = element.dataset.flSheet!;
    const tag = tags.find((candidate) => candidate.key === key);
    const trail = trails[key] ?? [];
    const items = tag ? (trail.length ? cascadeItems({ path: trail[trail.length - 1] }) : sheetRoot(tag)) : [];
    const item = items.find((candidate) => candidate.key === element.dataset.flRow);
    if (!item) return false;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      const rows = [...(element.closest(".fl-sheet")?.querySelectorAll<HTMLButtonElement>("[data-fl-row]") ?? [])].filter((row) => !row.disabled);
      const at = rows.indexOf(element as HTMLButtonElement);
      rows[(at + (event.key === "ArrowDown" ? 1 : -1) + rows.length) % rows.length]?.focus({ preventScroll: false });
      return true;
    }
    if (event.key === "ArrowRight") {
      if (item.folder && item.path) { drill(key, item.path); requestAnimationFrame(() => focusSheetRow(key)); }
      return true;
    }
    if (event.key === "Enter") { activateRow(key, item, event); return true; }
    return sheetNav(event, key);
  }
  /** Keys shared by a sheet's rows and the sheet itself: ← and Esc walk back out. */
  function sheetNav(event: KeyboardEvent<HTMLElement>, key: string): boolean {
    const depth = trails[key]?.length ?? 0;
    if (event.key === " ") { togglePin(key); return true; }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") { focusSheetRow(key); return true; }
    if (event.key === "ArrowLeft" && !depth) { if (mode === "down") focusTagKey(key); return true; }
    if (event.key !== "ArrowLeft" && event.key !== "Escape") return false;
    if (depth) { back(key); requestAnimationFrame(() => focusSheetRow(key)); }
    else { closeSheet(key); if (mode === "down") focusTagKey(key); else focusStage(); }
    return true;
  }
  function onKeyDown(event: KeyboardEvent<HTMLDivElement>): void {
    if (event.defaultPrevented || event.nativeEvent.isComposing || event.key === "Process" || event.keyCode === 229) return;
    const element = event.target as HTMLElement;
    const row = element.closest<HTMLElement>("[data-fl-row]");
    const tag = element.closest<HTMLElement>("[data-fl-tag]");
    const sheet = element.closest<HTMLElement>(".fl-sheet");
    let handled = row ? rowKeys(event, row) : tag ? tagKeys(event, tag) : sheet && element === sheet ? sheetNav(event, sheet.dataset.flSheet!) : false;
    if (!handled && event.key === "Escape") {
      if (sheet) { const key = sheet.dataset.flSheet!; closeSheet(key); if (mode === "down") focusTagKey(key); else focusStage(); }
      else { retract(); focusStage(); }
      handled = true;
    }
    if (handled) { event.preventDefault(); event.stopPropagation(); }
  }

  function tagBody(tag: Tag): JSX.Element {
    if (tag.kind === "drive" && tag.drive) {
      const drive = tag.drive;
      return <><DriveIcon small system={drive.system} cloud={drive.cloud} />
        <span className="fl-drive"><b>{tag.label}</b>{drive.used == null ? <i className="fl-meter is-unknown" />
          : <i className={`fl-meter${drive.used >= 0.9 ? " is-low" : ""}`}><i style={{ width: `${drive.used * 100}%` }} /></i>}</span></>;
    }
    if (tag.kind === "recent") {
      return <><span className="fl-fan" aria-hidden>{RECENT.slice(0, compact ? 2 : 4).map((path, index, list) => <i key={path} style={{ "--fl-tilt": `${(index - (list.length - 1) / 2) * 7}deg` } as CSSProperties}>
        <NextIcon name={fileIcon(path)} size={10} /></i>)}</span><span>{tag.label}</span></>;
    }
    const icon: NextIconName = tag.kind === "custom" ? "folder-closed" : "folder-open";
    return <>{tag.kind === "drive-group" ? <DriveIcon small /> : <NextIcon name={icon} size={14} />}<span>{tag.label}</span>
      {tag.kind === "opened" && <i className="fl-live" title={`已打开 · ${tag.window}`} />}
      {tag.count != null && tag.kind !== "custom" && <em className="fl-badge">{tag.count}</em>}</>;
  }
  function tagTitle(tag: Tag): string {
    if (tag.kind === "drive" && tag.drive) return `${tag.drive.name}${tag.drive.free ? ` · 可用 ${tag.drive.free} / ${tag.drive.total}` : " · 容量未知"} · 单击${SHORT_VERB[target]}`;
    if (tag.kind === "opened") return `${tag.path} · 已打开（${tag.window}）· 单击切换到该窗口`;
    if (tag.path) return `${tag.path} · 单击${SHORT_VERB[target]} · 悬停看里面 · 拖动排序`;
    return `${tag.label} · 单击或悬停展开`;
  }
  function renderTag(tag: Tag, order: number): JSX.Element {
    const pinned = pins.includes(tag.key);
    const open = pinned || hover === tag.key;
    const lifted = dragging?.kind === "tag" && dragging.key === tag.key;
    return <div key={tag.key} className={`fl-hang${lifted ? " is-lifted" : ""}`} data-fl-slot={tag.key} style={{ marginTop: sag(tag.key), "--i": order } as CSSProperties}>
      <Peg className={`fl-peg${pinned ? " is-on" : ""}`} />
      <button type="button" className={`fl-tag is-${tag.kind}${open ? " is-open" : ""}${pinned ? " is-pinned" : ""}${flash === tag.key ? " is-flash" : ""}`}
        data-fl-tag={tag.key} data-fl-drag title={tagTitle(tag)}
        aria-label={tag.kind === "drive" && tag.drive ? tag.drive.name : tag.label} aria-haspopup="menu" aria-expanded={open}
        onPointerEnter={() => enterTag(tag)} onPointerLeave={leaveSoon}
        onPointerDown={(event) => beginGesture(event, { kind: "tag", key: tag.key, label: tag.label, path: tag.path, removable: tag.kind === "custom" })}
        onMouseDown={(event) => { if (event.button === 1) event.preventDefault(); }}
        onAuxClick={(event) => { if (event.button === 1) toggleSheet(tag.key); }}
        onClick={(event) => { if (event.detail <= 1) activateTag(tag, event); }}>
        {tagBody(tag)}
      </button>
    </div>;
  }
  function renderSheet(key: string): JSX.Element | null {
    const tag = tags.find((candidate) => candidate.key === key);
    const frame = frames[key];
    if (!tag || !frame) return null;
    const trail = trails[key] ?? [];
    const here = trail[trail.length - 1] ?? tag.path;
    const items = trail.length ? cascadeItems({ path: here }) : sheetRoot(tag);
    const pinned = pins.includes(key);
    const crumbs = [tag.kind === "drive" && tag.drive ? tag.drive.name : tag.label, ...trail.map(locationName)];
    const maxHeight = stageSize.height - FOOTER - frame.top - 12;
    return <section key={key} className={`fl-sheet${pinned ? " is-pinned" : ""}${mode === "down" ? "" : " is-loose"}`} data-fl-sheet={key} role="menu" aria-label={crumbs.join(" › ")} tabIndex={-1}
      style={{ left: frame.left, top: frame.top, width: SHEET_WIDTH, maxHeight }}
      onPointerEnter={() => clearTimeout(hoverTimer.current)} onPointerLeave={() => { if (!pinned) leaveSoon(); }}>
      <button type="button" className={`fl-clip${pinned ? " is-on" : ""}`} aria-pressed={pinned} aria-label={pinned ? `松开 ${crumbs[0]}` : `夹住 ${crumbs[0]}`}
        title={pinned ? "松开夹子（Space）" : "夹住：指针离开、绳子收起后仍挂着（Space）"} onClick={() => togglePin(key)}>
        <Peg closed={pinned} className="fl-clip-peg" />
      </button>
      <header className="fl-sheet-head">
        {trail.length > 0 && <button type="button" className="fl-back" title="上一级（←）" aria-label="上一级" onClick={() => back(key)}><NextIcon name="chevron-left" size={12} /></button>}
        <span className="fl-crumbs">{crumbs.map((crumb, index) => <Fragment key={index}>{index > 0 && <i>›</i>}
          <button type="button" disabled={index === crumbs.length - 1} title={index ? trail[index - 1] : tag.path ?? crumb} onClick={() => back(key, index)}>{crumb}</button></Fragment>)}</span>
        <span className="fl-count">{items.filter((item) => !item.disabled).length}</span>
        {here && <button type="button" className="fl-go" title={`${route.verb}「${locationName(here)}」 · 目标 ${route.window}`}
          onClick={(event) => go(folderMenuItem(here), event)}>{SHORT_VERB[target]}</button>}
      </header>
      <div className="fl-sheet-body" key={here ?? key}>
        {items.map((item) => <button type="button" key={item.key} role="menuitem" className={`fm-row fl-sheet-row${item.drive ? " is-drive" : ""}`} style={{ minHeight: rowHeight }}
          disabled={item.disabled} title={item.path ?? item.label} data-fl-row={item.key} data-fl-sheet={key} data-fl-drag
          onPointerDown={(event) => { if (item.path && !item.disabled) beginGesture(event, { kind: "path", path: item.path, label: item.label, folder: !!item.folder, from: "sheet" }); }}
          onClick={(event) => { if (event.detail <= 1) activateRow(key, item, event); }}>
          {item.drive ? <DriveIcon small cloud={item.drive.cloud} /> : <NextIcon name={item.icon} size={15} />}
          <span className="fm-row-label">{item.label}</span>
          {itemMeta(item)}
          {item.source === "opened" && item.path && !custom.some((path) => samePath(path, item.path!)) && <span role="button" tabIndex={-1} className="fl-row-act" title="挂到绳上"
            onPointerDown={(event) => event.stopPropagation()} onClick={(event) => { event.stopPropagation(); hang(item.path!, custom.length); }}><NextIcon name="pin" size={11} /></span>}
          {item.folder && item.path && <span role="button" tabIndex={-1} className="fl-row-act fl-row-in" title="看里面（→）" aria-label={`看里面 ${item.label}`}
            onPointerDown={(event) => event.stopPropagation()} onClick={(event) => { event.stopPropagation(); drill(key, item.path!); }}><NextIcon name="chevron-right" size={11} /></span>}
        </button>)}
      </div>
    </section>;
  }
  function renderDesk(): JSX.Element {
    const dropping = ghost?.over === "desk";
    if (target === "other") {
      return <div className={`fl-desk is-other${dropping ? " is-drop" : ""}`} style={desk} aria-label={`样例目标窗口：${route.window}`}>
        <div className="fl-desk-title"><NextIcon name="code" size={14} /><span>{route.window}</span><span className="fl-desk-controls" aria-hidden><i>―</i><i>□</i><i>×</i></span></div>
        <div className="fl-desk-code" aria-hidden>{[62, 44, 78, 30, 56, 70, 38, 64, 24, 50].map((size, index) => <i key={index} style={{ width: `${size}%`, marginLeft: index % 3 ? 18 : 0 }} />)}</div>
      </div>;
    }
    const error = errorMessages[deskPath];
    const entries = sortEntries(directories[deskPath] ?? []);
    return <div className={`fl-desk is-${target}${dropping ? " is-drop" : ""}`} style={desk} aria-label={`样例目标窗口：${route.window}`}>
      <div className="fl-desk-title"><NextIcon name={target === "dialog" ? "file" : "folder-open"} size={14} /><span>{target === "dialog" ? route.window : `资源管理器 — ${locationName(deskPath)}`}</span>
        <span className="fl-desk-controls" aria-hidden>{target === "explorer" && <><i>―</i><i>□</i></>}<i>×</i></span></div>
      <div key={deskPulse} className={`fl-desk-address${deskPulse ? " is-pulse" : ""}`}>
        <span>此电脑</span>{crumbsOf(deskPath).map((path) => <Fragment key={path}><i>›</i><span>{locationName(path)}</span></Fragment>)}
      </div>
      <div className="fl-desk-list" role="list">
        {error ? <p className="fl-desk-empty">{error}</p> : !entries.length ? <p className="fl-desk-empty">此文件夹为空</p>
          : entries.map((entry) => {
            const path = joinPath(deskPath, entry.name);
            return <button type="button" key={path} role="listitem" className={`fl-desk-row${deskSelected === path ? " is-selected" : ""}`} data-fl-drag title={`${path}${entry.folder ? " · 双击打开 · 拖到顶边挂上绳" : ""}`}
              onPointerDown={(event) => beginGesture(event, { kind: "path", path, label: entry.name, folder: !!entry.folder, from: "desk" })}
              onClick={() => { if (suppressClick.current) return; setDeskSelected(path); if (mode === "down") retract(); }}
              onDoubleClick={() => { if (entry.folder) { setDeskPath(path); setDeskSelected(undefined); } }}>
              <NextIcon name={entry.icon ?? (entry.folder ? "folder-closed" : "file")} size={14} /><span>{entry.name}</span><span>{entry.modified}</span><span>{entry.size ?? ""}</span>
            </button>;
          })}
      </div>
      {target === "dialog" && <div className="fl-desk-save"><span>文件名</span><span className="fl-desk-field">新建文本文档.txt</span><span className="fl-desk-button is-primary">保存</span><span className="fl-desk-button">取消</span></div>}
    </div>;
  }

  const ghostSource = dragging;
  const ghostStatus = !ghost || !ghostSource ? ""
    : ghost.over === "line" ? ghostSource.kind === "tag" ? ghostSource.removable ? "调整位置" : "自动项，位置固定" : ghostSource.folder ? "挂到这里" : "只挂文件夹"
    : ghost.over === "off" ? "松开取下（可撤销）"
    : ghost.over === "desk" ? ghostSource.kind === "path" && !ghostSource.folder ? `发送到 ${route.window}` : route.verb
    : ghostSource.kind === "path" && ghostSource.from === "desk" ? "拖到顶边挂上绳" : "松开取消";
  const blocked = ghost?.over === "line" && ghostSource && (ghostSource.kind === "tag" ? !ghostSource.removable : !ghostSource.folder);
  const hint = mode === "down"
    ? <>单击 {route.verb}<i>·</i>悬停 看里面<i>·</i>点夹子 夹住<i>·</i>拖动排序，拖到托盘取下<i>·</i>把文件夹拖到绳上挂起<i>·</i>Esc 收起</>
    : <>指针停在顶边约 0.2 秒露出细绳（点击照常穿透）<i>·</i>再停一下整条落下<i>·</i>沿顶边滑动不会触发<i>·</i>舞台获焦时 ↓ 直接落下</>;
  return <div className={`fm-layer fl-layer${ghost ? " is-dragging" : ""}`} ref={layerRef} hidden={!visible} aria-hidden={!visible} onKeyDown={onKeyDown}
    style={{ "--fm-font": `${settings.menuFontSize}px`, "--fl-band": `${BAND_HEIGHT}px` } as CSSProperties}>
    {renderDesk()}
    <div className={`fl-edge${mode === "hidden" ? "" : " is-off"}`} aria-hidden />
    {!seen && mode === "hidden" && <div className="fl-edge-hint" aria-hidden><NextIcon name="arrow-up" size={11} />把指针停在屏幕顶边</div>}
    <div className={`fl-thread${mode === "peek" || (mode === "hidden" && pins.length) ? " is-on" : ""}`} aria-hidden>
      <svg width={width} height={16}><path d={cordPath(width, 4, 2)} /></svg>
      {tags.map((tag) => { const slot = slots[tag.key]; if (!slot) return null; const center = slot.left + slot.width / 2;
        return <i key={tag.key} className={pins.includes(tag.key) ? "is-on" : ""} style={{ left: center - 2, top: cordY(center, width, 4, 2) - 3 }} />; })}
    </div>
    <div className={`fl-band is-${mode}`} ref={bandRef} role="toolbar" aria-label="文件晾衣绳" aria-hidden={mode !== "down"}>
      <svg className="fl-cord" width={width} height={CORD_Y + SAG + 4} aria-hidden><path d={cordPath(width)} /></svg>
      <div className={`fl-line${compact ? " is-compact" : ""}`}>
        <div className="fl-hang fl-anchor" data-fl-slot="anchor" style={{ marginTop: sag("anchor") }}>
          <Peg className="fl-peg" />
          <span className="fl-anchor-chip" title={`目标窗口：${route.window} · 单击绳上的文件夹 = ${route.verb}`}>
            <NextIcon name={target === "dialog" ? "file" : target === "explorer" ? "folder-open" : "code"} size={12} />
            {!compact && <><b>{route.window}</b><em>单击{SHORT_VERB[target]}</em></>}
          </span>
        </div>
        {(() => { let order = 1; return groups.map((group, index) => <Fragment key={index}>
          {index > 0 && <span className="fl-knot" data-fl-slot={`knot-${index}`} style={{ "--fl-knot": `${7 + sag(`knot-${index}`) - 3}px` } as CSSProperties} aria-hidden />}
          {group.map((tag) => renderTag(tag, order++))}
        </Fragment>); })()}
        <div className="fl-hang fl-hooks" data-fl-slot="hooks" style={{ marginTop: sag("hooks"), "--i": tags.length + 1 } as CSSProperties}>
          <Peg className="fl-peg" />
          <span className="fl-hook-row">
            {removed && <button type="button" className="fl-undo" onClick={undoRemove}>已取下「{locationName(removed.path)}」<b>撤销</b></button>}
            <button type="button" className="fl-add" title="挂上新目录…（也可以把文件夹直接拖到绳上）" aria-label="挂上新目录"
              onClick={() => onNotice("预览：选择文件夹并挂到绳上（菜单保持落下）")}><NextIcon name="plus" size={13} /></button>
          </span>
        </div>
      </div>
      {ghost?.insert != null && <span className="fl-insert" style={{ left: insertX(ghost.insert), top: CORD_Y + sag(`custom:${custom[Math.min(ghost.insert, custom.length - 1)] ?? ""}`) - 2 }} aria-hidden />}
    </div>
    {sheetKeys.map(renderSheet)}
    {dragging?.kind === "tag" && dragging.removable && <div className={`fl-tray${ghost?.over === "off" ? " is-over" : ""}`} style={tray} aria-hidden>
      <NextIcon name="delete" size={14} />拖到这里取下</div>}
    {ghost && ghostSource && <div className={`fl-ghost is-${ghost.over ?? "none"}${blocked ? " is-blocked" : ""}`} style={{ left: ghost.x + 14, top: ghost.y + 12 }} aria-hidden>
      <NextIcon name={ghostSource.kind === "path" && !ghostSource.folder ? fileIcon(ghostSource.label) : "folder-closed"} size={13} /><span>{ghostSource.label}</span><em>{ghostStatus}</em>
    </div>}
    <div className="fm-hint fl-hint" style={{ left: 14, bottom: FOOTER + 12, maxWidth: width - 28 }}>{hint}</div>
  </div>;
}
