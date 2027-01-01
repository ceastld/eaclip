import { useEffect, useState } from "react";
import "./GpuiUpdateSettingsPreview.css";
import { updateHistoryUrl } from "./HelpHub";

type Phase = "idle" | "checking" | "available" | "downloading" | "preparing" | "restarting" | "latest" | "error";
type Copy = readonly [string, string];

export function GpuiUpdateSettingsPreview({ language, initialAvailable = false }: { language: "zh" | "en"; initialAvailable?: boolean }): JSX.Element {
  const copy = (value: Copy) => value[language === "en" ? 1 : 0];
  const [phase, setPhase] = useState<Phase>(initialAvailable ? "available" : "idle");
  const [showHistory, setShowHistory] = useState(false);
  const [autoCheck, setAutoCheck] = useState(true);
  const [progress, setProgress] = useState(0);
  useEffect(() => {
    if (phase === "checking") {
      const timer = setTimeout(() => setPhase("available"), 650);
      return () => clearTimeout(timer);
    }
    if (phase === "downloading") {
      const timer = setInterval(() => setProgress((value) => Math.min(100, value + 8)), 180);
      return () => clearInterval(timer);
    }
    if (phase === "preparing" || phase === "restarting") {
      const timer = setTimeout(() => setPhase(phase === "preparing" ? "restarting" : "latest"), 900);
      return () => clearTimeout(timer);
    }
  }, [phase]);
  useEffect(() => {
    if (phase === "downloading" && progress === 100) setPhase("preparing");
  }, [phase, progress]);
  const busy = ["checking", "downloading", "preparing", "restarting"].includes(phase);
  const available = ["available", "downloading", "preparing", "restarting"].includes(phase);
  const status: Record<Phase, Copy> = {
    idle: ["检查是否有新版本", "Check for a new version"],
    checking: ["正在检查更新…", "Checking…"],
    available: ["发现新版本 0.31.31", "Version 0.31.31 is available"],
    downloading: [`正在下载更新 · ${progress}%`, `Downloading update · ${progress}%`],
    preparing: ["正在校验更新…", "Verifying the update…"],
    restarting: ["正在安装并重新启动…", "Installing and restarting…"],
    latest: ["已是最新版本", "You're up to date"],
    error: ["暂时无法下载，请稍后重试", "Download unavailable. Please try again."]
  };
  return <section className="update-preview" aria-label={copy(["关于与更新", "Updates"])}>
    <div className="update-preview-product"><strong>EaClip</strong>
      <span>{phase === "latest" ? "0.31.31" : "0.31.30"} · Windows x64</span></div>
    <div className="settings-preview-card update-preview-card">
      <div className="update-preview-action">
        <span role="status" aria-live="polite">{copy(status[phase])}</span>
        <button type="button" disabled={busy} onClick={() => {
          if (phase === "available") { setProgress(0); setPhase("downloading"); }
          else setPhase("checking");
        }}>{copy(phase === "available" ? ["更新并重启", "Update & restart"]
          : busy ? ["请稍候", "Please wait"] : phase === "error" ? ["重试", "Retry"] : ["检查更新", "Check updates"])}</button>
        <button type="button" onClick={() => setShowHistory(!showHistory)} aria-expanded={showHistory}>
          {copy(["更新记录 ↗", "Update history ↗"])}</button>
      </div>
      {showHistory && <p className="update-preview-hint">{copy(["将在浏览器中打开 ", "Would open "])}{updateHistoryUrl}</p>}
      {phase === "downloading" && <progress max={100} value={progress} aria-label={copy(["下载进度", "Download progress"])} />}
      {available && <div className="update-preview-notes">
        <span>{copy(["更新内容", "What's new"])}</span>
        <p>{copy(["修复便捷粘贴的键盘响应与退出行为，提升日常使用稳定性。", "Fixes quick paste keyboard handling and exit behavior for more reliable everyday use."])}</p>
      </div>}
      <p className="update-preview-hint">{copy(["更新后自动重新打开，历史与设置会保留。", "The app reopens after updating. Your history and settings are kept."])}</p>
      <label className="update-preview-action">
        {copy(["自动检查更新", "Automatically check for updates"])}
        <input type="checkbox" role="switch" checked={autoCheck} onChange={event => setAutoCheck(event.currentTarget.checked)} />
      </label>
      <p className="update-preview-hint">{copy(autoCheck
        ? ["启动约 1 分钟后检查，之后每 24 小时检查一次。", "Checks about a minute after startup and every 24 hours after that."]
        : ["已关闭自动检查。仍可手动检查更新。", "Only checks when you click Check for updates."])}</p>
    </div>
    <dl className="update-preview-paths">
      <div><dt>{copy(["安装位置", "Installed in"])}</dt><dd>{"C:\\Users\\Example\\AppData\\Local\\Programs\\ClipHostRust"}</dd></div>
      <div><dt>{copy(["数据目录", "Data folder"])}</dt><dd>{"C:\\Users\\Example\\Documents\\Quicker\\Ceastld"}</dd></div>
    </dl>
    <div className="update-preview-fixture"><span>{copy(["固定样例 · 不执行真实更新", "Sample preview · no actual update"])}</span>
      <select aria-label={copy(["更新预览状态", "Update preview state"])} value={phase} onChange={(event) => {
        setProgress(40); setPhase(event.target.value as Phase);
      }}>
        <option value="idle">{copy(["初始", "Idle"])}</option><option value="checking">{copy(["检查中", "Checking"])}</option>
        <option value="available">{copy(["有新版本", "Available"])}</option><option value="downloading">{copy(["下载中", "Downloading"])}</option>
        <option value="preparing">{copy(["校验中", "Verifying"])}</option><option value="restarting">{copy(["安装重启", "Restarting"])}</option>
        <option value="latest">{copy(["最新", "Up to date"])}</option><option value="error">{copy(["失败重试", "Error"])}</option>
      </select>
    </div>
  </section>;
}
