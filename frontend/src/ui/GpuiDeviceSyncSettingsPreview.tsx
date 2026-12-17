import { useId } from "react";
import { NextIcon } from "./GpuiAlignmentNextStage";
import { setDeviceSyncPreviewContent, type DeviceSyncSettingsPreviewState } from "./deviceSyncSettingsPreviewModel";
import "./GpuiDeviceSyncSettingsPreview.css";

export type GpuiDeviceSyncSettingsPreviewProps = {
  language: "zh" | "en";
  value: DeviceSyncSettingsPreviewState;
  onChange: (state: DeviceSyncSettingsPreviewState) => void;
  showDevices?: boolean;
};
type Copy = readonly [string, string];

/** Controlled fixed samples only. Never connects to a host or uses system clipboard/storage. */
export function GpuiDeviceSyncSettingsPreview({ language, value, onChange, showDevices = true }: GpuiDeviceSyncSettingsPreviewProps): JSX.Element {
  const copy = (text: Copy): string => text[language === "en" ? 1 : 0];
  const id = useId();
  const manageDevices = (): void => {
    const url = new URL(window.location.href);
    url.searchParams.set("view", "main");
    url.searchParams.set("mainPage", "devices");
    url.searchParams.delete("width");
    url.searchParams.delete("height");
    url.searchParams.delete("settingsPage");
    window.location.assign(url.href);
  };
  return <section className="device-sync-settings-preview" lang={language === "en" ? "en" : "zh-CN"} aria-label={copy(["设备同步", "Device sync"])}>
    <div className="dssp-card">
      <div className="dssp-master-row">
        <div className="dssp-control-copy"><h2>{copy(["剪贴板同步", "Clipboard sync"])}</h2>
          <p id={`${id}-note`}>{copy(["手动配对后自动同步。同账号设备需登录后另行开启。", "Manual pairs sync automatically. Sign in to enable account sync."])}</p></div>
        <button type="button" role="switch" aria-label={copy(["剪贴板同步", "Clipboard sync"])} aria-checked={value.enabled}
          aria-describedby={`${id}-note`} className={`dssp-switch${value.enabled ? " is-on" : ""}`}
          onClick={() => onChange({ ...value, enabled: !value.enabled })}><span aria-hidden="true" /></button>
      </div>
      <div className="dssp-content-row" role="group" aria-label={copy(["同步内容", "Sync content"])}>
        <span>{copy(["同步内容", "Content"])}</span><div className="dssp-content-choices">
          {([ ["textEnabled", ["文本", "Text"]], ["imageEnabled", ["图片", "Images"]] ] as const).map(([field, label]) => {
            const lastSelected = value[field] && !(field === "textEnabled" ? value.imageEnabled : value.textEnabled);
            return <label key={field} title={lastSelected ? copy(["至少保留一种同步内容", "Keep at least one content type"]) : undefined}>
              <input type="checkbox" checked={value[field]} disabled={lastSelected}
                onChange={() => onChange(setDeviceSyncPreviewContent(value, field, !value[field]))} /><span>{copy(label)}</span>
            </label>;
          })}
        </div>
      </div>
    </div>
    {showDevices && <section className="dssp-devices-section" aria-labelledby={`${id}-devices`}>
      <div className="dssp-section-heading"><h3 id={`${id}-devices`}>{language === "en" ? `Paired devices · ${value.devices.length}` : `已配对设备 · ${value.devices.length}`}</h3>
        <button type="button" className="dssp-text-button" onClick={manageDevices}>{copy(["管理设备", "Manage devices"])}<NextIcon name="chevron-right" size={12} /></button></div>
      <div className="dssp-card">{value.devices.map((device) => <div className="dssp-device-row" key={device.id}>
        <NextIcon name={device.kind} size={18} />
        <span className="dssp-device-name" title={language === "en" ? device.nameEn : device.name}>{language === "en" ? device.nameEn : device.name}</span>
        <span className="dssp-device-status"><span className="dssp-status-dot" aria-hidden="true" />
          {copy(!value.enabled ? ["已暂停", "Paused"] : device.online ? ["就绪", "Ready"] : ["离线", "Offline"])}</span>
      </div>)}</div>
    </section>}
  </section>;
}
