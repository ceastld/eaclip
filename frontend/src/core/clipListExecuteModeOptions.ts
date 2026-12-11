import type { ClipListExecuteMode } from "../core/clipHostExecutionContext";

export type ClipListExecuteModeOption = {
  value: ClipListExecuteMode;
  label: string;
  description: string;
};

export const CLIP_LIST_EXECUTE_MODE_OPTIONS: readonly ClipListExecuteModeOption[] = [
  {
    value: 1,
    label: "单击粘贴",
    description: "单击列表项即粘贴到目标窗口"
  },
  {
    value: 2,
    label: "单击复制，双击粘贴",
    description: "单击仅复制到剪贴板，双击再粘贴"
  },
  {
    value: 3,
    label: "双击粘贴",
    description: "仅双击列表项时粘贴"
  }
];

export function clipListExecuteModeLabel(mode: ClipListExecuteMode): string {
  return CLIP_LIST_EXECUTE_MODE_OPTIONS.find((opt) => opt.value === mode)?.label ?? "单击粘贴";
}

export type ClipListItemHoverPrimaryActionKind = "copy" | "paste";

export type ClipListItemHoverPrimaryAction = {
  kind: ClipListItemHoverPrimaryActionKind;
  label: string;
  ariaLabel: string;
  title: string;
};

/** Hover toolbar primary button: complements row click/double-click for the active execute mode. */
export function getClipListItemHoverPrimaryAction(mode: ClipListExecuteMode): ClipListItemHoverPrimaryAction {
  if (mode === 1) {
    return {
      kind: "copy",
      label: "复制",
      ariaLabel: "复制到剪贴板",
      title: "复制到剪贴板（单击列表项已粘贴）"
    };
  }

  if (mode === 2) {
    return {
      kind: "paste",
      label: "粘贴",
      ariaLabel: "粘贴",
      title: "粘贴到目标窗口（单击列表项已复制）"
    };
  }

  return {
    kind: "paste",
    label: "粘贴",
    ariaLabel: "粘贴",
    title: "粘贴到目标窗口（双击列表项或点此粘贴）"
  };
}
