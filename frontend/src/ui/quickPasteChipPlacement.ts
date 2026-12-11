import type { ClipItemDto } from "../core/apiClient";
import {
  canQuickPasteSimulateInput,
  resolveQuickPasteOpenTarget
} from "../core/quickPasteRowActions";

/** Whether the selected quick-paste item exposes shortcut actions (simulate / open). */
export function hasQuickPasteRowActions(item: ClipItemDto): boolean {
  return canQuickPasteSimulateInput(item) || resolveQuickPasteOpenTarget(item) !== null;
}
