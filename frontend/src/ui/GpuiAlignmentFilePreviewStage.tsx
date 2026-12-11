import { useEffect, useRef, useState, type ChangeEvent } from "react";
import { NextIcon, NextTitlebar } from "./GpuiAlignmentNextStage";
import sampleVideoUrl from "../../../host/shared/windows/tests/fixtures/hover-video.mp4?url";
import "./GpuiAlignmentFilePreviewStage.css";

type MediaKind = "image" | "gif" | "video";
type PreviewState = "ready" | "loading" | "error";
function mediaTime(value: number): string {
  const seconds = Math.max(0, Math.floor(Number.isFinite(value) ? value : 0));
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}
const FILES = [
  { kind: "image", name: "山间日落.png", meta: "640 × 400 · 284 KB" },
  { kind: "gif", name: "色彩循环.gif", meta: "32 × 20 · 动画 GIF" },
  { kind: "video", name: "山间旅行.mp4", meta: "视频 · 默认静音" }
] as const;
const POSTER = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(
  '<svg xmlns="http://www.w3.org/2000/svg" width="640" height="400" viewBox="0 0 640 400"><defs><linearGradient id="sky" x2="0" y2="1"><stop stop-color="#aac8cd"/><stop offset="1" stop-color="#eac9ad"/></linearGradient></defs><path fill="url(#sky)" d="M0 0h640v400H0z"/><circle fill="#ffe7ba" cx="450" cy="125" r="43"/><path fill="#7c9ca0" d="M0 270 180 125 340 283 470 192 640 294v106H0z"/><path fill="#4d757e" d="M0 315 160 230 292 320 420 244 640 340v60H0z"/><path fill="#34545e" d="m0 350 174-49 200 57 152-35 114 37v40H0z"/><path fill="none" stroke="#c3d4ce" stroke-width="9" opacity=".6" d="M0 377q180-45 348-2t292-3"/></svg>'
)}`;
// Existing native hover fixture: two frames with distinct delays and a loop.
const GIF = "data:image/gif;base64,R0lGODlhIAAUAIEAANIeUAAAAAAAAAAAACH/C05FVFNDQVBFMi4wAwEAAAAh+QQACAAAACwAAAAAIAAUAAAIKwABCBxIsKDBgwgTKlzIsKHDhxAjSpxIsaLFixgzatzIsaPHjyBDihypMCAAIfkEARgAAQAsAAAAACAAFACBHtJQAAAAAAAAAAAACCsAAQgcSLCgwYMIEypcyLChw4cQI0qcSLGixYsYM2rcyLGjx48gQ4ocqTAgADs=";

/** Isolated design fixture; selected files remain browser-local object URLs. */
export function GpuiAlignmentFilePreviewStage(): JSX.Element {
  const [kind, setKind] = useState<MediaKind>("video");
  const [visible, setVisible] = useState(true);
  const [state, setState] = useState<PreviewState>("ready");
  const [playing, setPlaying] = useState(false);
  const [position, setPosition] = useState(0);
  const [duration, setDuration] = useState(0);
  const [source, setSource] = useState({ url: sampleVideoUrl, name: "山间旅行.mp4" });
  const [playError, setPlayError] = useState(false);
  const videoRef = useRef<HTMLVideoElement>(null);
  const hoverTimer = useRef<number>();
  const leaveTimer = useRef<number>();
  const sample = FILES.find((file) => file.kind === kind)!;
  const fileName = kind === "video" ? source.name : sample.name;

  useEffect(() => () => {
    window.clearTimeout(hoverTimer.current);
    window.clearTimeout(leaveTimer.current);
  }, []);
  useEffect(() => () => {
    if (source.url.startsWith("blob:")) URL.revokeObjectURL(source.url);
  }, [source]);
  useEffect(() => {
    setPlaying(false);
    setPlayError(false);
    setPosition(0);
  }, [kind, source, visible, state]);

  const show = (next: MediaKind) => {
    window.clearTimeout(hoverTimer.current);
    window.clearTimeout(leaveTimer.current);
    setKind(next);
    setVisible(true);
    setState("ready");
  };
  const hover = (next: MediaKind) => {
    window.clearTimeout(hoverTimer.current);
    window.clearTimeout(leaveTimer.current);
    hoverTimer.current = window.setTimeout(() => show(next), 500);
  };
  const leave = () => {
    window.clearTimeout(hoverTimer.current);
    window.clearTimeout(leaveTimer.current);
    leaveTimer.current = window.setTimeout(() => setVisible(false), 180);
  };
  const keep = () => {
    window.clearTimeout(hoverTimer.current);
    window.clearTimeout(leaveTimer.current);
  };
  const toggleVideo = () => {
    const video = videoRef.current;
    if (!video) return;
    if (video.paused) {
      video.muted = true;
      void video.play().catch(() => {
        if (videoRef.current === video) { setPlayError(true); setPlaying(false); }
      });
    } else video.pause();
  };
  const chooseVideo = (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0];
    if (!file) return;
    setSource({ url: URL.createObjectURL(file), name: file.name });
    show("video");
    event.target.value = "";
  };
  const status = state === "loading" ? "正在读取…"
    : state === "error" || playError ? "无法预览此文件"
    : kind === "video" ? `${playing ? "播放中 · 点击暂停" : "点击播放"} · 静音 · ${mediaTime(position)} / ${mediaTime(duration)}`
    : kind === "gif" ? "动图自动播放" : sample.meta;

  return <section className="file-preview-design" aria-label="文件悬浮预览设计舞台">
    <div className="file-preview-design-toolbar">
      <span>悬停 0.5 秒预览，也可点击样例</span>
      <label>状态 <select value={state} onChange={(event) => { keep(); setState(event.target.value as PreviewState); setVisible(true); }}>
        <option value="ready">正常</option><option value="loading">加载中</option><option value="error">文件不可用</option>
      </select></label>
      <label className="file-preview-design-picker">选择本地视频
        <input type="file" accept="video/*,.mkv,.m2ts,.ts" onChange={chooseVideo} />
      </label>
    </div>
    <div className="file-preview-design-desktop">
      <section className="file-preview-design-window" aria-label="剪贴板文件列表">
        <NextTitlebar view="clipboard" onView={() => {}} paused={false} onPausedChange={() => {}}
          search={{ view: "clipboard", query: "", onQuery: () => {} }} />
        <nav><NextIcon name="all" /><span>默认</span><NextIcon name="text" /><span>文本</span><NextIcon name="image" /><span>图片</span><NextIcon name="file" /><b>文件</b></nav>
        <div className="file-preview-design-rows">
          {FILES.map((file, index) => <button key={file.kind} type="button"
            className={kind === file.kind ? "is-selected" : ""}
            onMouseEnter={() => hover(file.kind)} onMouseLeave={leave}
            onFocus={() => hover(file.kind)} onBlur={leave} onClick={() => show(file.kind)}
            aria-pressed={kind === file.kind} title={`D:\\示例\\${file.name}`}>
            <span className="file-preview-design-index">{index + 1}</span>
            <NextIcon name={file.kind === "image" || file.kind === "gif" ? "image" : "file"} />
            <span><strong>{file.kind === "video" ? source.name : file.name}</strong><small>{file.meta}</small></span>
          </button>)}
        </div>
        <footer><span>3 条</span><NextIcon name="gear" /></footer>
      </section>
      <div className="file-preview-design-popup-slot">
        {visible && <aside className="file-preview-design-popup" data-kind={kind} data-state={state}
          aria-label="悬浮文件预览" onMouseEnter={keep} onMouseLeave={leave}>
          <div className="file-preview-design-media">
            {state === "loading" ? <span className="file-preview-design-placeholder">正在读取…</span>
              : state === "error" || playError ? <span className="file-preview-design-placeholder">无法预览此文件</span>
              : kind === "video" ? <button type="button" className="file-preview-design-video" onClick={toggleVideo}
                aria-label={playing ? "暂停视频" : "播放视频"} aria-pressed={playing}>
                <video key={source.url} ref={videoRef} src={source.url} muted playsInline preload="metadata"
                  onLoadedMetadata={(event) => setDuration(event.currentTarget.duration)}
                  onTimeUpdate={(event) => setPosition(event.currentTarget.currentTime)}
                  onPlaying={() => setPlaying(true)} onPause={() => setPlaying(false)} onEnded={() => setPlaying(false)}
                  onError={() => { setPlayError(true); setPlaying(false); }} />
                <span className="file-preview-design-play"><NextIcon name={playing ? "pause" : "play"} size={22} /></span>
              </button>
              : <img className={kind === "gif" ? "is-gif" : ""} src={kind === "gif" ? GIF : POSTER}
                alt={kind === "gif" ? "双色循环 GIF 样例" : "山间日落图片样例"} />}
          </div>
          <footer><strong title={fileName}>{fileName}</strong><span aria-live="polite">{status}</span></footer>
        </aside>}
      </div>
    </div>
    <p>图片和 GIF 直接预览；视频点击后静音播放。移到弹层可继续查看，离开后关闭。样例视频与原生验收共用，选择的本地文件只留在浏览器内。</p>
  </section>;
}
