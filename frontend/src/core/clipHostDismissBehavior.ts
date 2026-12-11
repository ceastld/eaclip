export type ClipHostDismissBehavior = "hide" | "edgeHide" | "fold";

export function normalizeClipHostDismissBehavior(value: unknown): ClipHostDismissBehavior {
  const raw = typeof value === "string" ? value.trim() : "";
  switch (raw.toLowerCase()) {
    case "hide":
      return "hide";
    case "fold":
      return "fold";
    case "edgehide":
    default:
      return "edgeHide";
  }
}

export const CLIP_HOST_DISMISS_BEHAVIOR_OPTIONS: ReadonlyArray<{
  value: ClipHostDismissBehavior;
  label: string;
  title: string;
}> = [
  {
    value: "hide",
    label: "普通隐藏",
    title: "失去焦点后完全隐藏窗口。"
  },
  {
    value: "edgeHide",
    label: "贴边隐藏",
    title: "窗口失去焦点时贴边收起；关闭后保持原位。"
  },
  {
    value: "fold",
    label: "自动折叠",
    title: "失去焦点后收成标题栏，鼠标移入再展开。"
  }
];
