import { useEffect, useRef, useState, type CSSProperties } from "react";
import "./GpuiAlignmentHoverPlacementStage.css";

// 2026-10-24 proposal: hover image placement while moving across items.
// The current rule picks a side per image (right if the image fits there),
// so big and small images flip left/right and the popup jumps in size.
const SCREEN = { width: 1120, height: 640 };
const WINDOW = { width: 340, height: 560, top: 40 };
const GAP = 8;
const PAD = 12;
const CAPTION = 34;
const ROW = 62;
const LIST_TOP = 74;
const MAX_HEIGHT = SCREEN.height - 16;
/** Proposal: right side is preferred when it has at least this much room. */
const COMFORT = 480;
/** A locked side is "too small" for an image below this fitted width... */
const USABLE_WIDTH = 240;
/** ...and only gives way when the other side shows it this much larger. */
const SWITCH_GAIN = 1.6;
const COLD_DELAY = 500;
const WARM_GRACE = 400;

type Mode = "current" | "locked" | "smart";
type Side = "left" | "right";
type Sample = { id: string; label: string; width: number; height: number; size: string; hue: number };

const SAMPLES: Sample[] = [
  { id: "a", label: "截图", width: 1920, height: 1080, size: "2.1 MB", hue: 205 },
  { id: "b", label: "头像", width: 160, height: 160, size: "18 KB", hue: 18 },
  { id: "c", label: "手机截图", width: 1080, height: 2340, size: "1.4 MB", hue: 265 },
  { id: "d", label: "全景照片", width: 4000, height: 1100, size: "4.8 MB", hue: 150 },
  { id: "e", label: "表情包", width: 300, height: 300, size: "96 KB", hue: 40 },
  { id: "f", label: "设计稿", width: 1440, height: 900, size: "860 KB", hue: 330 },
  { id: "g", label: "小图标", width: 64, height: 64, size: "3 KB", hue: 190 },
  { id: "h", label: "文档扫描", width: 2480, height: 3508, size: "3.2 MB", hue: 95 }
];

function art(sample: Sample): string {
  const { width: w, height: h, hue } = sample;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" preserveAspectRatio="none"><defs><linearGradient id="g" x2="0" y2="1"><stop stop-color="hsl(${hue} 45% 78%)"/><stop offset="1" stop-color="hsl(${(hue + 40) % 360} 50% 62%)"/></linearGradient></defs><rect width="${w}" height="${h}" fill="url(#g)"/><path d="M0 ${h * 0.72} L${w * 0.3} ${h * 0.45} L${w * 0.55} ${h * 0.68} L${w * 0.78} ${h * 0.5} L${w} ${h * 0.66} V${h} H0Z" fill="hsl(${hue} 30% 32%)" opacity=".85"/><circle cx="${w * 0.72}" cy="${h * 0.26}" r="${Math.min(w, h) * 0.09}" fill="#fff6d6"/></svg>`)}`;
}

type Placement = { side: Side; left: number; top: number; width: number; height: number; image: { width: number; height: number } };

function rooms(windowLeft: number): Record<Side, number> {
  return {
    right: SCREEN.width - (windowLeft + WINDOW.width + GAP),
    left: windowLeft - GAP
  };
}

/** Fit a natural image into a box without enlarging it. */
function fit(sample: Sample, maxWidth: number, maxHeight: number): { width: number; height: number } {
  const ratio = Math.min(1, maxWidth / sample.width, maxHeight / sample.height);
  return { width: Math.max(1, Math.round(sample.width * ratio)), height: Math.max(1, Math.round(sample.height * ratio)) };
}

function fitOn(sample: Sample, room: number): { width: number; height: number } {
  return fit(sample, Math.min(room, 960) - 2 * PAD, MAX_HEIGHT - 2 * PAD - CAPTION);
}

function place(mode: Mode, sample: Sample, rowTop: number, windowLeft: number, locked: Side | null): Placement {
  const room = rooms(windowLeft);
  const other = (side: Side): Side => side === "right" ? "left" : "right";
  let side: Side;
  if (mode === "current") {
    // Same as the native image_side: right when the desired width fits there.
    const desired = Math.min(sample.width + 2 * PAD, 960);
    side = room.right >= desired ? "right" : room.left >= desired ? "left" : room.right >= room.left ? "right" : "left";
  } else if (mode === "locked") {
    side = locked ?? (room.right >= COMFORT || room.right >= room.left ? "right" : "left");
  } else {
    // Smart lock: the first preview picks a side that is never both small and
    // the smaller one. Later previews keep it unless this image would be
    // unusably small there and clearly larger on the other side; then the
    // lock moves once to that side.
    side = locked ?? (room.right >= COMFORT || room.right >= room.left ? "right" : "left");
    const here = fitOn(sample, room[side]);
    const there = fitOn(sample, room[other(side)]);
    if (here.width < USABLE_WIDTH && there.width * there.height >= here.width * here.height * SWITCH_GAIN * SWITCH_GAIN) {
      side = other(side);
    }
  }
  const image = fitOn(sample, room[side]);
  const width = Math.max(image.width + 2 * PAD, 180);
  const height = image.height + 2 * PAD + CAPTION;
  const left = side === "right" ? windowLeft + WINDOW.width + GAP : windowLeft - GAP - width;
  const top = Math.max(8, Math.min(rowTop, SCREEN.height - 8 - height));
  return { side, left, top, width, height, image };
}

/** Isolated stage: compare placement rules while moving across image items. */
export function GpuiAlignmentHoverPlacementStage(): JSX.Element {
  const [mode, setMode] = useState<Mode>("smart");
  const [windowLeft, setWindowLeft] = useState(560);
  const [active, setActive] = useState<string | null>(null);
  const [placement, setPlacement] = useState<Placement | null>(null);
  const [playing, setPlaying] = useState(false);
  const [stats, setStats] = useState({ flips: 0, resizes: 0, shows: 0 });
  const lockedSide = useRef<Side | null>(null);
  const shown = useRef(false);
  const warmUntil = useRef(0);
  const showTimer = useRef<number>();
  const hideTimer = useRef<number>();
  const playTimer = useRef<number>();
  const last = useRef<Placement | null>(null);

  useEffect(() => () => { clearTimeout(showTimer.current); clearTimeout(hideTimer.current); clearInterval(playTimer.current); }, []);
  useEffect(() => { reset(); }, [mode, windowLeft]);

  function reset(): void {
    clearTimeout(showTimer.current);
    clearTimeout(hideTimer.current);
    clearInterval(playTimer.current);
    playTimer.current = undefined;
    setPlaying(false);
    shown.current = false;
    warmUntil.current = 0;
    lockedSide.current = null;
    last.current = null;
    setActive(null);
    setPlacement(null);
    setStats({ flips: 0, resizes: 0, shows: 0 });
  }

  function show(id: string): void {
    const index = SAMPLES.findIndex((sample) => sample.id === id);
    const next = place(mode, SAMPLES[index], WINDOW.top + LIST_TOP + index * ROW, windowLeft, lockedSide.current);
    if (mode !== "current") lockedSide.current = next.side;
    const previous = last.current;
    setStats((old) => ({
      shows: old.shows + 1,
      flips: old.flips + (previous && previous.side !== next.side ? 1 : 0),
      resizes: old.resizes + (previous && (previous.width !== next.width || previous.height !== next.height) ? 1 : 0)
    }));
    last.current = next;
    shown.current = true;
    setActive(id);
    setPlacement(next);
  }
  function enter(id: string): void {
    clearTimeout(hideTimer.current);
    clearTimeout(showTimer.current);
    if (shown.current || performance.now() < warmUntil.current) { show(id); return; }
    // A new warm session may choose its side again.
    lockedSide.current = null;
    last.current = null;
    showTimer.current = window.setTimeout(() => show(id), COLD_DELAY);
  }
  function leave(): void {
    clearTimeout(showTimer.current);
    hideTimer.current = window.setTimeout(() => {
      if (shown.current) warmUntil.current = performance.now() + WARM_GRACE;
      shown.current = false;
      setActive(null);
      setPlacement(null);
    }, 180);
  }
  function togglePlay(): void {
    if (playing) { clearInterval(playTimer.current); setPlaying(false); return; }
    reset();
    let step = 0;
    show(SAMPLES[0].id);
    playTimer.current = window.setInterval(() => {
      step += 1;
      if (step >= SAMPLES.length * 2) { clearInterval(playTimer.current); setPlaying(false); return; }
      show(SAMPLES[step % SAMPLES.length].id);
    }, 650);
    setPlaying(true);
  }

  const room = rooms(windowLeft);
  const sample = SAMPLES.find((entry) => entry.id === active);
  return <section className="hpl-design" aria-label="悬浮预览位置设计舞台">
    <div className="hpl-toolbar">
      <div className="hpl-segmented" role="radiogroup" aria-label="定位规则">
        {([["current", "按图片选边（当前）"], ["locked", "锁定一侧（上一版）"], ["smart", "优化锁定（提案）"]] as const).map(([value, label]) =>
          <button key={value} type="button" role="radio" aria-checked={mode === value} className={mode === value ? "is-active" : ""}
            onClick={() => setMode(value)}>{label}</button>)}
      </div>
      <div className="hpl-presets" aria-label="主窗口位置预设">
        {([["右侧宽敞", 120], ["居中", 390], ["右侧较窄", 470], ["右侧很窄", 620]] as const).map(([label, left]) =>
          <button key={label} type="button" className={windowLeft === left ? "is-active" : ""} onClick={() => setWindowLeft(left)}>{label}</button>)}
      </div>
      <label className="hpl-range">主窗口位置
        <input type="range" min={0} max={SCREEN.width - WINDOW.width} step={10} value={windowLeft}
          onChange={(event) => setWindowLeft(Number(event.target.value))} />
      </label>
      <button type="button" className="hpl-play" onClick={togglePlay}>{playing ? "停止" : "自动逐条经过"}</button>
      <span className="hpl-stats">换边 <b className={stats.flips ? "is-bad" : ""}>{stats.flips}</b> 次 · 尺寸变化 <b>{stats.resizes}</b> 次 · 共 {stats.shows} 次</span>
    </div>
    <div className="hpl-screen" style={{ width: SCREEN.width, height: SCREEN.height } as CSSProperties} aria-label="模拟屏幕">
      <span className="hpl-room is-left" style={{ width: Math.max(0, room.left) }}>左侧 {Math.max(0, room.left)}</span>
      <span className="hpl-room is-right" style={{ left: windowLeft + WINDOW.width + GAP, width: Math.max(0, room.right) }}>右侧 {Math.max(0, room.right)}</span>
      <section className="hpl-window" style={{ left: windowLeft, top: WINDOW.top, width: WINDOW.width, height: WINDOW.height }} aria-label="剪贴板主窗口">
        <header><span>剪贴板</span><i /></header>
        <ul onPointerLeave={leave}>
          {SAMPLES.map((entry) => <li key={entry.id} className={active === entry.id ? "is-active" : ""}
            onPointerEnter={() => enter(entry.id)}>
            <img src={art(entry)} alt="" style={{ aspectRatio: `${entry.width} / ${entry.height}` }} />
            <span><b>图片 · {entry.width} × {entry.height}</b><small>{entry.label} · {entry.size}</small></span>
          </li>)}
        </ul>
      </section>
      {placement && sample && <aside className={`hpl-popup${mode === "current" ? "" : " is-smooth"}`} aria-label="图片预览"
        style={{ left: placement.left, top: placement.top, width: placement.width, height: placement.height }}>
        <div className="hpl-media">
          <img key={sample.id} src={art(sample)} alt={sample.label} style={{ width: placement.image.width, height: placement.image.height }} />
        </div>
        <footer><b>{sample.label}</b><span>{sample.width} × {sample.height} · {sample.size}</span></footer>
      </aside>}
    </div>
    <ul className="hpl-rules">
      <li><b>当前</b>：每张图单独选边。右侧放得下这张图就放右边，否则放左边，所以大图、小图交替时会左右来回跳。</li>
      <li><b>锁定一侧（上一版）</b>：一轮连续悬停只在第一次显示时选边，之后一直不换边。</li>
      <li><b>优化锁定（提案）</b>：第一次显示时，右侧至少 {COMFORT} 宽就用右侧，否则用空间更大的一侧，所以不会锁在既小又窄的一侧。之后保持这一侧，只有当某张图在这侧宽度不足 {USABLE_WIDTH}、而另一侧能显示到 {SWITCH_GAIN} 倍以上时，才换到另一侧，并改为锁定那一侧，不会来回跳。离开列表超过 0.4 秒后，下一轮重新选边。</li>
      <li>三种都在 160ms 内平滑过渡位置和尺寸、图片淡入（当前规则只有换边时是跳过去的）。用预设或拖动「主窗口位置」制造不同的左右空间，「自动逐条经过」连续经过两遍并统计换边次数。</li>
    </ul>
  </section>;
}
