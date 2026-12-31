import type { ClipItemDto, ClipPinOverlayProviderApi } from "../core/apiClient";
import { clipApi } from "../core/apiClient";
import { postQuickPasteSimulateText } from "../core/clipHostWindowBridge";
import { pinOverlayProviderLabel, runQuickPastePinOverlay } from "../core/quickPastePinOverlay";
import type { QuickPasteArmedAction } from "../core/quickPasteArmedAction";
import {
  getQuickPasteRowActionLabel,
  quickPasteActionKeyLabel,
  listQuickPasteRowActions,
  type QuickPasteOpenTarget,
  type QuickPasteRowAction,
  type QuickPasteRowActionsConfig,
  DEFAULT_QUICK_PASTE_ROW_ACTIONS_CONFIG
} from "../core/quickPasteRowActions";
import { ClipListItemFaIcon, faLightFolderOpen, faLightLink, faLightThumbtack } from "./clipListItemFaIcons";
import { faLightKeyboard } from "./mainHostSidebarIcons";
import type { FaIconGlyph } from "./clipListItemFaIcons";

type QuickPasteActionChipProps = {
  item: ClipItemDto;
  armedAction: QuickPasteArmedAction | null;
  rowActionsConfig?: QuickPasteRowActionsConfig;
  pinProvider?: ClipPinOverlayProviderApi | null;
};

function actionIcon(action: QuickPasteRowAction): FaIconGlyph {
  if (action.kind === "pin") {
    return faLightThumbtack;
  }
  if (action.kind === "simulate") {
    return faLightKeyboard;
  }
  return action.target.kind === "uri" ? faLightLink : faLightFolderOpen;
}

function isActionArmed(itemId: string, armedAction: QuickPasteArmedAction | null, action: QuickPasteRowAction): boolean {
  if (!armedAction || armedAction.itemId !== itemId) {
    return false;
  }
  if (action.kind === "pin") {
    return armedAction.kind === "pin";
  }
  if (action.kind === "simulate") {
    return armedAction.kind === "simulate";
  }
  return armedAction.kind === "open";
}

async function runOpenAction(item: ClipItemDto, target: QuickPasteOpenTarget): Promise<void> {
  if (import.meta.env.DEV && !window.chrome?.webview?.postMessage) {
    console.log("[quick-paste] open", { itemId: item.id, target });
    return;
  }
  try {
    if (target.kind === "uri") {
      await clipApi.openShellUri(target.uri);
      return;
    }
    if (item.id && (item.kind === "FileClipItem" || item.kind === "ImageClipItem")) {
      await clipApi.openClipItemPath(item.id, target.path);
      return;
    }
    await clipApi.openShellPath(target.path);
  } catch (error) {
    console.warn("[quick-paste] open failed", error);
  }
}

/** Horizontal quick-paste action bar with keyboard shortcut badges (display only; host handles keys). */
export function QuickPasteActionChip({
  item,
  armedAction,
  rowActionsConfig = DEFAULT_QUICK_PASTE_ROW_ACTIONS_CONFIG,
  pinProvider = null
}: QuickPasteActionChipProps): JSX.Element | null {
  const actions = listQuickPasteRowActions(item, rowActionsConfig, { pinProvider });
  const itemId = item.id ?? "";

  if (actions.length === 0) {
    return null;
  }

  return (
    <div className="quick-paste-overlay-preview__actions">
      <div className="quick-paste-action-chip" role="group" aria-label="快捷操作">
        {actions.map((action) => {
          const label = getQuickPasteRowActionLabel(action);
          const shortcutLabel = quickPasteActionKeyLabel(rowActionsConfig, action.shortcutKey);
          const armed = isActionArmed(itemId, armedAction, action);
          const title =
            action.kind === "pin"
              ? `${pinOverlayProviderLabel(action.provider)} ${label}`
              : `${shortcutLabel} ${label}`.trim();

          const onClick = (): void => {
            if (!itemId) {
              return;
            }
            if (action.kind === "pin") {
              void runQuickPastePinOverlay(itemId, action.provider);
              return;
            }
            if (action.kind === "simulate") {
              if (import.meta.env.DEV && !window.chrome?.webview?.postMessage) {
                console.log("[quick-paste] simulateText", { itemId });
                return;
              }
              postQuickPasteSimulateText(itemId);
              return;
            }
            void runOpenAction(item, action.target);
          };

          return (
            <button
              key={`${action.kind}-${action.shortcutKey}`}
              type="button"
              className={[
                "quick-paste-action-chip__btn",
                "quick-paste-action-chip__btn--clickable",
                armed ? "quick-paste-action-chip__btn--armed" : ""
              ]
                .filter(Boolean)
                .join(" ")}
              title={title}
              aria-label={title}
              aria-pressed={armed}
              onClick={onClick}
            >
              {shortcutLabel && (
                <span className="quick-paste-action-chip__shortcut" aria-hidden="true">
                  {shortcutLabel}
                </span>
              )}
              <ClipListItemFaIcon glyph={actionIcon(action)} className="quick-paste-action-chip__icon" />
              <span className="quick-paste-action-chip__label">{label}</span>
            </button>
          );
        })}
      </div>
    </div>
  );
}
