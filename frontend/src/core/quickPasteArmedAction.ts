import type { ClipPinOverlayProviderApi } from "./apiClient";
import type { QuickPasteOpenTarget, QuickPasteRowAction } from "./quickPasteRowActions";

/** Action armed via keyboard shortcut; committed on Alt release by the host. */
export type QuickPasteArmedAction =
  | { kind: "pin"; itemId: string; provider: ClipPinOverlayProviderApi }
  | { kind: "simulate"; itemId: string }
  | { kind: "open"; itemId: string; target: QuickPasteOpenTarget };

export type QuickPasteArmedActionBridge = {
  itemId: string | null;
  armedKind: "pin" | "simulate" | "open" | null;
  pinProvider?: ClipPinOverlayProviderApi;
  openTargetKind?: "uri" | "path";
  openTargetValue?: string;
};

export function deserializeQuickPasteArmedActionFromState(detail: {
  armedItemId?: string | null;
  armedKind?: "pin" | "simulate" | "open" | null;
  pinProvider?: ClipPinOverlayProviderApi | null;
  openTargetKind?: "uri" | "path";
  openTargetValue?: string;
}): QuickPasteArmedAction | null {
  const itemId = detail.armedItemId ?? null;
  const armedKind = detail.armedKind ?? null;
  if (!itemId || !armedKind) {
    return null;
  }

  if (armedKind === "pin") {
    const provider = detail.pinProvider;
    if (provider !== "snipaste" && provider !== "pixpin") {
      return null;
    }
    return { kind: "pin", itemId, provider };
  }

  if (armedKind === "simulate") {
    return { kind: "simulate", itemId };
  }

  const openTargetKind = detail.openTargetKind;
  const openTargetValue = detail.openTargetValue?.trim();
  if (!openTargetKind || !openTargetValue) {
    return null;
  }

  return {
    kind: "open",
    itemId,
    target:
      openTargetKind === "uri"
        ? { kind: "uri", uri: openTargetValue }
        : { kind: "path", path: openTargetValue }
  };
}

export function serializeQuickPasteArmedAction(
  action: QuickPasteArmedAction | null
): QuickPasteArmedActionBridge {
  if (!action) {
    return { itemId: null, armedKind: null };
  }

  if (action.kind === "pin") {
    return { itemId: action.itemId, armedKind: "pin", pinProvider: action.provider };
  }

  if (action.kind === "simulate") {
    return { itemId: action.itemId, armedKind: "simulate" };
  }

  return {
    itemId: action.itemId,
    armedKind: "open",
    openTargetKind: action.target.kind,
    openTargetValue: action.target.kind === "uri" ? action.target.uri : action.target.path
  };
}

export function armedActionFromRowAction(
  itemId: string,
  action: QuickPasteRowAction
): QuickPasteArmedAction {
  if (action.kind === "pin") {
    return { kind: "pin", itemId, provider: action.provider };
  }
  if (action.kind === "simulate") {
    return { kind: "simulate", itemId };
  }
  return { kind: "open", itemId, target: action.target };
}
