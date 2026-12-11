/** Shared fixed peers for UI design only; no discovery or production state. */
export type GpuiLanPeerSample = {
  id: string; name: string; kind: "desktop" | "laptop" | "phone"; online: boolean; paired: boolean;
};
export const GPUI_LAN_PAIRED_PEER_SAMPLES: readonly GpuiLanPeerSample[] = [
  { id: "work", name: "工作笔记本", kind: "laptop", online: true, paired: true },
  { id: "home", name: "家用电脑", kind: "desktop", online: false, paired: true }
];
