import { useState } from "react";
import "./GpuiAlignmentDeviceSync.css";

type SyncPeer = { id: string; name: string; online: boolean };

function Toggle({ label, note, value, onChange }: {
  label: string; note?: string; value: boolean; onChange: () => void;
}): JSX.Element {
  return <div className="lan-row lan-sync-toggle">
    <span className="lan-row-text"><b>{label}</b>{note && <small>{note}</small>}</span>
    <button type="button" className={`lan-switch${value ? " is-on" : ""}`} role="switch"
      aria-label={label} aria-checked={value} onClick={onChange}><span /></button>
  </div>;
}

/** Fixed design state only: never contacts the host or reads the clipboard. */
export function GpuiAlignmentDeviceSync({ peers }: { peers: SyncPeer[] }): JSX.Element {
  const [enabled, setEnabled] = useState(true);
  const [content, setContent] = useState({ textEnabled: true, imageEnabled: true });
  const [filesToHistory, setFilesToHistory] = useState(false);
  return <section className="lan-connection-section lan-sync-settings" aria-labelledby="lan-sync-heading">
    <div className="lan-section-heading"><h3 id="lan-sync-heading">剪贴板同步</h3></div>
    <div className="lan-card">
      <Toggle label="自动同步剪贴板" value={enabled} onChange={() => setEnabled(!enabled)}
        note="配对后自动同步所选内容" />
      <div className="lan-sync-content" role="group" aria-label="同步内容"><span>同步内容</span>
        {([["textEnabled", "文本"], ["imageEnabled", "图片"]] as const).map(([field, label]) => {
          const lastSelected = content[field] && !(field === "textEnabled" ? content.imageEnabled : content.textEnabled);
          return <label key={field} title={lastSelected ? "至少保留一种同步内容" : undefined}>
            <input type="checkbox" checked={content[field]} disabled={lastSelected}
              onChange={() => setContent((current) => ({ ...current, [field]: !current[field] }))} /><span>{label}</span>
          </label>;
        })}
      </div>
      {peers.map((peer) => <div className="lan-sync-peer-status" key={peer.id}>
        <b title={peer.name}>{peer.name}</b><span>{!enabled ? "已暂停" : peer.online ? "就绪" : "离线"}</span>
      </div>)}
    </div>
    <div className="lan-section-heading lan-sync-file-heading"><h3>收到的文件</h3></div>
    <div className="lan-card lan-sync-file-setting">
      <Toggle label="加入剪贴板列表" value={filesToHistory} onChange={() => setFilesToHistory(!filesToHistory)}
        note="手动接收后，可从列表快速打开。" />
    </div>
  </section>;
}
