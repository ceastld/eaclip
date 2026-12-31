import type { ClipItemDto, ClipPinOverlayProviderApi } from "./apiClient";
import { getSingleLinePathCandidateForListItem, looksLikeSingleLineProbedLocalPath } from "./localPathProbe";
import { canQuickPastePinOverlay } from "./quickPastePinOverlay";

function quickPasteRowText(item: ClipItemDto): string {
  return (item.displayText || item.summary || item.title || "").replace(/\s+/g, " ").trim();
}

export type QuickPasteOpenTarget =
  | { kind: "uri"; uri: string }
  | { kind: "path"; path: string };

const URL_IN_TEXT_RE = /(?:https?:\/\/|www\.)[^\s<>"']+/i;
const TILDE_PATH_RE = /^~[\\/]/;

function trimTrailingUrlPunctuation(raw: string): string {
  return raw.replace(/[.,;:!?)\]\}>]+$/u, "");
}

function tryHttpUri(raw: string): string | null {
  const trimmed = trimTrailingUrlPunctuation(raw.trim());
  if (!trimmed) {
    return null;
  }
  const normalized = /^www\./i.test(trimmed) ? `https://${trimmed}` : trimmed;
  try {
    const parsed = new URL(normalized);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
      return null;
    }
    return parsed.href;
  } catch {
    return null;
  }
}

function tryWindowsPath(line: string): string | null {
  const t = trimTrailingUrlPunctuation(line.trim());
  if (!t) {
    return null;
  }
  if (TILDE_PATH_RE.test(t)) {
    return t;
  }
  if (looksLikeSingleLineProbedLocalPath(t)) {
    return t.replace(/\//g, "\\");
  }
  return null;
}

function extractUrlFromText(text: string): string | null {
  const match = text.match(URL_IN_TEXT_RE);
  if (!match) {
    return null;
  }
  return tryHttpUri(match[0]);
}

export type QuickPasteShortcutActionKind = "auto" | "simulate" | "open" | "none";

export type QuickPasteRowActionsConfig = {
  shortcut1: QuickPasteShortcutActionKind;
  shortcut2: QuickPasteShortcutActionKind;
  actionKeyLabels?: readonly string[];
};

export const DEFAULT_QUICK_PASTE_ROW_ACTIONS_CONFIG: QuickPasteRowActionsConfig = {
  shortcut1: "auto",
  shortcut2: "auto"
};

export type QuickPasteRowActionsOptions = {
  pinProvider?: ClipPinOverlayProviderApi | null;
};

export function normalizeQuickPasteShortcutActionKind(
  raw: string | undefined | null
): QuickPasteShortcutActionKind {
  const value = String(raw ?? "").trim().toLowerCase();
  if (value === "simulate" || value === "open" || value === "none" || value === "auto") {
    return value;
  }
  return "auto";
}

export function parseQuickPasteRowActionsConfig(detail: {
  shortcut1Action?: string | null;
  shortcut2Action?: string | null;
  actionKeyLabels?: readonly string[];
} | null | undefined): QuickPasteRowActionsConfig {
  return {
    shortcut1: normalizeQuickPasteShortcutActionKind(detail?.shortcut1Action),
    shortcut2: normalizeQuickPasteShortcutActionKind(detail?.shortcut2Action),
    ...(Array.isArray(detail?.actionKeyLabels) ? { actionKeyLabels: detail.actionKeyLabels } : {})
  };
}

/** Display label for a stable action slot; empty is explicitly unbound. */
export function quickPasteActionKeyLabel(config: QuickPasteRowActionsConfig, slot: number): string {
  return config.actionKeyLabels?.[slot - 1] ?? String(slot);
}

export type QuickPasteRowAction =
  | { kind: "pin"; shortcutKey: number; provider: ClipPinOverlayProviderApi }
  | { kind: "simulate"; shortcutKey: number }
  | { kind: "open"; shortcutKey: number; target: QuickPasteOpenTarget };

export function getQuickPasteRowActionLabel(action: QuickPasteRowAction): string {
  switch (action.kind) {
    case "pin":
      return "贴图";
    case "simulate":
      return "模拟输入";
    case "open":
      return "打开";
    default:
      return "";
  }
}

/** Auto-ordered slots: pin (image) → simulate (text) → open. */
export function listAutoQuickPasteRowActions(
  item: ClipItemDto,
  options: QuickPasteRowActionsOptions = {}
): QuickPasteRowAction[] {
  const actions: QuickPasteRowAction[] = [];
  let shortcutKey = 1;
  const pinProvider = options.pinProvider ?? null;

  if (pinProvider && canQuickPastePinOverlay(item)) {
    actions.push({ kind: "pin", shortcutKey, provider: pinProvider });
    shortcutKey += 1;
  }

  if (canQuickPasteSimulateInput(item)) {
    actions.push({ kind: "simulate", shortcutKey });
    shortcutKey += 1;
  }

  const openTarget = resolveQuickPasteOpenTarget(item);
  if (openTarget) {
    actions.push({ kind: "open", shortcutKey, target: openTarget });
  }

  return actions;
}

function resolveConfiguredShortcutAction(
  item: ClipItemDto,
  shortcutKey: number,
  configured: QuickPasteShortcutActionKind,
  options: QuickPasteRowActionsOptions
): QuickPasteRowAction | null {
  if (configured === "none") {
    return null;
  }

  if (configured === "auto") {
    return listAutoQuickPasteRowActions(item, options).find((entry) => entry.shortcutKey === shortcutKey) ?? null;
  }

  if (configured === "simulate" && canQuickPasteSimulateInput(item)) {
    return { kind: "simulate", shortcutKey };
  }

  const openTarget = resolveQuickPasteOpenTarget(item);
  if (configured === "open" && openTarget) {
    return { kind: "open", shortcutKey, target: openTarget };
  }

  return null;
}

/** Ordered quick-paste row actions with 1-based shortcut keys. */
export function listQuickPasteRowActions(
  item: ClipItemDto,
  config: QuickPasteRowActionsConfig = DEFAULT_QUICK_PASTE_ROW_ACTIONS_CONFIG,
  options: QuickPasteRowActionsOptions = {}
): QuickPasteRowAction[] {
  const actions: QuickPasteRowAction[] = [];
  const bindings: Array<{ shortcutKey: number; configured: QuickPasteShortcutActionKind }> = [
    { shortcutKey: 1, configured: config.shortcut1 },
    { shortcutKey: 2, configured: config.shortcut2 }
  ];

  for (const binding of bindings) {
    const action = resolveConfiguredShortcutAction(
      item,
      binding.shortcutKey,
      binding.configured,
      options
    );
    if (action) {
      actions.push(action);
    }
  }

  return actions;
}

/** Whether the row can offer simulate-input (type text into the paste target). */
export function canQuickPasteSimulateInput(item: ClipItemDto): boolean {
  if (item.kind === "FileClipItem" || item.kind === "ImageClipItem") {
    return false;
  }
  const text = quickPasteRowText(item);
  return text.length > 0 && text !== "…";
}

/** First openable URL or local path for the row, if any. */
export function resolveQuickPasteOpenTarget(item: ClipItemDto): QuickPasteOpenTarget | null {
  if (item.kind === "ImageClipItem") {
    const path = item.filePaths?.[0]?.trim();
    return path ? { kind: "path", path } : null;
  }

  if (item.kind === "FileClipItem") {
    const path = item.filePaths?.[0]?.trim();
    return path ? { kind: "path", path } : null;
  }

  if (item.kind === "LinkClipItem") {
    const fromSummary = tryHttpUri(item.summary || "");
    if (fromSummary) {
      return { kind: "uri", uri: fromSummary };
    }
    const fromDisplay = extractUrlFromText(item.displayText || item.title || "");
    if (fromDisplay) {
      return { kind: "uri", uri: fromDisplay };
    }
  }

  const line = getSingleLinePathCandidateForListItem(item) || quickPasteRowText(item);
  const asPath = tryWindowsPath(line);
  if (asPath) {
    return { kind: "path", path: asPath };
  }

  const asUri = extractUrlFromText(line);
  if (asUri) {
    return { kind: "uri", uri: asUri };
  }

  return null;
}

/** Whether the item is a pin-able raster image (ignores installed pin tools). */
export function canQuickPastePinOverlayItem(item: ClipItemDto): boolean {
  return canQuickPastePinOverlay(item);
}
