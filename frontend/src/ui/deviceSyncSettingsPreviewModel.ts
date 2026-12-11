/** Fixed design samples only; never reads or writes a host configuration. */
export type DeviceSyncSettingsPreviewDevice = {
  id: string;
  name: string;
  nameEn: string;
  kind: "laptop" | "desktop";
  online: boolean;
};
export type DeviceSyncSettingsPreviewState = {
  enabled: boolean;
  textEnabled: boolean;
  imageEnabled: boolean;
  devices: DeviceSyncSettingsPreviewDevice[];
};
export function createDeviceSyncSettingsPreviewState(): DeviceSyncSettingsPreviewState {
  return {
    enabled: true, textEnabled: true, imageEnabled: true,
    devices: [
      { id: "sample-studio-laptop", name: "工作笔记本", nameEn: "Studio laptop", kind: "laptop", online: true },
      { id: "sample-home-desktop", name: "家中台式机", nameEn: "Home desktop", kind: "desktop", online: false },
    ],
  };
}
export function setDeviceSyncPreviewContent(
  state: DeviceSyncSettingsPreviewState,
  field: "textEnabled" | "imageEnabled",
  enabled: boolean,
): DeviceSyncSettingsPreviewState {
  if (!enabled && !(field === "textEnabled" ? state.imageEnabled : state.textEnabled)) return state;
  return { ...state, [field]: enabled };
}
