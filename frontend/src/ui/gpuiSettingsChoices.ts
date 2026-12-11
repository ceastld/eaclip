import type { SettingsChoice } from "./GpuiSettingsSegments";

export function hideModeChoices(english: boolean): SettingsChoice<string>[] {
  return [
    { value: "hide", label: english ? "Normal" : "常规", description: english ? "Hide the window when it loses focus." : "失去焦点后完全隐藏窗口。" },
    { value: "edgeHide", label: english ? "Edge" : "贴边", description: english ? "Collapse at the screen edge; hover to expand." : "窗口贴屏幕边缘时自动收起，鼠标移入边缘再次展开。" },
    { value: "fold", label: english ? "Fold" : "折叠", description: english ? "Fold to the title bar when focus is lost; hover to expand." : "失去焦点后收成标题栏，鼠标移入再展开。" }
  ];
}

export function pasteModeChoices(english: boolean): SettingsChoice<number>[] {
  return [
    { value: 1, label: english ? "Click" : "单击", description: english ? "Click a list item to paste it." : "单击列表项即粘贴。" },
    { value: 2, label: english ? "Copy + 2×" : "复制＋双击", description: english ? "Click to copy; double-click to paste." : "单击复制到剪贴板，双击粘贴。" },
    { value: 3, label: english ? "2× click" : "双击", description: english ? "Double-click a list item to paste it." : "仅双击列表项时粘贴。" }
  ];
}
