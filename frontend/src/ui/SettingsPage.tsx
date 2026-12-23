import type { JSX, ReactNode } from "react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { NavLink, Navigate, Route, Routes, useLocation, useNavigate, useParams } from "react-router-dom";
import { applyStoredClipAppearance, clipApi, readStoredClipAppearanceRevision } from "../core/apiClient";
import { FilterBox } from "./FilterBox";
import type { ConfigCatalogItemDto, ConfigFormFieldDto, ConfigFormMessageDto, ConfigFormResponse } from "../core/apiClient";
import { mergeSettingsSaveResponse } from "../core/settingsSaveResponse";
import { SuperMenuCategoryPicker } from "./SuperMenuCategoryPicker";
import { CeaClipThemeChangeEvent } from "../core/clipThemePalette";
import { readThemeDomRevision } from "../core/uiThemeMode";
import { parseSettingsFormEditorKind, SettingsFormEditorKind } from "../core/settingsFormEditor";
import { USER_SETTINGS_CONFIG_ID, SettingsUserIntro } from "./SettingsUserIntro";
import {
  groupFieldsBySettingsGroup,
  compareSettingsFields,
  normalizeSettingsGroup,
  SettingsFieldGroupList
} from "./settingsFieldGroups";
import { settingsSections, matchesSettingsLayout, settingsPageLabel, settingsFieldLabel } from "./settingsLayout";
import { SettingsEnumPicker } from "./SettingsEnumPicker";
import { postClipboardHostChrome } from "../core/clipboardHostChrome";
import { postSettingsHostChrome } from "../core/settingsHostChrome";
import { isClipboardHostWindow, isMainHostWindow } from "../core/clipHostWindowBridge";
import { postMainHostChrome } from "../core/mainHostChrome";
import { patchClipHostTitleBarSession } from "../core/clipHostTitleBarChrome";
import {
  getMainHostSearchQuery,
  setMainHostSearchQuery,
  subscribeMainHostSearchQuery
} from "../core/mainHostSearchChrome";
import { publishMainHostSettingsCatalog } from "../core/mainHostSettingsNavBridge";
import {
  isMainHostMenuSettingsPath,
  MAIN_HOST_MENU_CONFIG_IDS
} from "../core/mainHostTitleBar";
import { SettingsProcessNamesEditor } from "./SettingsProcessNamesEditor";
import { SettingsFilterTabsEditor } from "./SettingsFilterTabsEditor";
import { FileMenuPathsEditor } from "./FileMenuPathsEditor";
import { SettingsFieldHelpHint } from "./SettingsFieldHelpHint";
import { formatHotkeyDisplay, hotkeyFromKeyboardEvent, normalizeHotkeyChord } from "../core/hotkeyChord";
import {
  formatWpfColorArgb,
  mergeHtmlColorIntoArgb,
  parseWpfColorHex,
  rgbToHtmlHex
} from "../core/wpfColor";
import { isClipHostWebView } from "../core/clipHostEnvironment";
import { pickImageFileViaBrowserInput } from "../core/browserImageFilePick";
import {
  dispatchWindowBackgroundImageChange,
  syncWindowBackgroundImageFromPath
} from "../core/clipWindowBackgroundImage";
import { PanelStylePicker } from "./PanelStylePicker";
import { SettingsThemeModePicker } from "./SettingsThemeModePicker";
import { isUiThemeModeField } from "./settingsUiThemeModeField";
import {
  CEA_CLIP_FILTER_TABS_CHANGED,
  CLIP_FILTER_ITEMS_FORM_KEY,
  dispatchClipFilterTabsChanged
} from "../core/clipFilterTabs";
import {
  dispatchPanelContentRefresh,
  isPanelStyleField,
  PANEL_STYLE_FIELD_KEY
} from "./settingsPanelStyleField";
import {
  collectPanelHostEmbedFieldRows,
  groupPanelHostEmbedFieldRows
} from "./settingsPanelHostEmbed";

/** Minimum interval between auto-save batches triggered by editing (leading + trailing timer). */
const SETTINGS_AUTO_SAVE_THROTTLE_MS = 1000;

/**
 * Hard cap for a single settings load RPC. The WebView bridge transport has no built-in
 * timeout, so a dropped/hung request (bridge not yet wired, transient host stall) would
 * otherwise leave the settings page stuck on the loading spinner forever. Reject instead
 * so the caller can surface an error and offer retry.
 */
const SETTINGS_LOAD_RPC_TIMEOUT_MS = 15000;

function withSettingsLoadTimeout<T>(promise: Promise<T>): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = window.setTimeout(() => {
      reject(new Error("加载设置超时，请重试"));
    }, SETTINGS_LOAD_RPC_TIMEOUT_MS);
    promise.then(
      (value) => {
        window.clearTimeout(timer);
        resolve(value);
      },
      (error) => {
        window.clearTimeout(timer);
        reject(error);
      }
    );
  });
}

async function syncUiThemeFromClipConfigAfterSettingsSave(): Promise<void> {
  try {
    const appearanceRevision = readStoredClipAppearanceRevision();
    const themeRevision = readThemeDomRevision();
    const config = await clipApi.getConfig({ syncAppearance: false });
    if (appearanceRevision !== readStoredClipAppearanceRevision() || themeRevision !== readThemeDomRevision()) {
      return;
    }
    applyStoredClipAppearance(config);
    window.dispatchEvent(new CustomEvent(CeaClipThemeChangeEvent, { detail: config }));
  } catch {
    // Host may be unavailable; ignore.
  }
}

import { ClipWindowPlacementSettings } from "./ClipWindowPlacementSettings";
import { PanelWindowPlacementSettings } from "./PanelWindowPlacementSettings";
import {
  TRIGGER_SETTINGS_CONFIG_ID,
  isClipTriggerSettingsConfig,
  isClipWindowPlacementCompositeField,
  shouldRenderClipWindowPlacementBlock
} from "./settingsClipWindowPlacement";
import {
  isPanelWindowPlacementCompositeField,
  PANEL_CONFIG_ID,
  shouldRenderPanelWindowPlacementBlock
} from "./settingsPanelWindowPlacement";
import { normalizeEnumSelectionItems } from "./settingsEnumField";
import { SettingsQuickPasteShortcutsNote } from "./SettingsQuickPasteShortcutsNote";
import { SettingsRichTextMode } from "./SettingsRichTextMode";
import { MobileSyncSettings } from "./MobileSyncSettings";
import { MOBILE_SYNC_UI_VISIBLE } from "../core/mobileSyncFeature";

type FormsCacheEntry = {
  configId: string;
  configLabel: string;
  fields: ConfigFormFieldDto[];
};

type FieldRowModel = {
  configId: string;
  configLabel: string;
  field: ConfigFormFieldDto;
};

function groupFieldRowsBySettingsGroup(rows: readonly FieldRowModel[]): [string, FieldRowModel[]][] {
  const sorted = [...rows].sort((a, b) => compareSettingsFields(a.field, b.field));
  const map = new Map<string, FieldRowModel[]>();
  for (const row of sorted) {
    const group = normalizeSettingsGroup(row.field.group);
    const bucket = map.get(group);
    if (bucket) {
      bucket.push(row);
    } else {
      map.set(group, [row]);
    }
  }
  return [...map.entries()];
}

function groupSearchResultsByConfig(
  rows: readonly FieldRowModel[]
): { configId: string; configLabel: string; groups: [string, FieldRowModel[]][] }[] {
  const byConfig = new Map<string, FieldRowModel[]>();
  for (const row of rows) {
    const bucket = byConfig.get(row.configId);
    if (bucket) {
      bucket.push(row);
    } else {
      byConfig.set(row.configId, [row]);
    }
  }

  return [...byConfig.entries()]
    .map(([configId, configRows]) => ({
      configId,
      configLabel: configRows[0]?.configLabel ?? configId,
      groups: groupFieldRowsBySettingsGroup(configRows)
    }))
    .sort((a, b) => a.configLabel.localeCompare(b.configLabel, "zh-CN"));
}

function folderPickComposite(configId: string, fieldKey: string): string {
  return `${configId}\u001f${fieldKey}`;
}

function normalizeField(field: ConfigFormFieldDto): ConfigFormFieldDto {
  if (field.inputType !== "enum") {
    return field;
  }

  const selectionItems = normalizeEnumSelectionItems(field);
  return {
    ...field,
    selectionItems,
    options: selectionItems.map((x) => x.key)
  };
}

export function normalizeFields(fields: ConfigFormFieldDto[]): ConfigFormFieldDto[] {
  return (fields ?? []).map((field) => {
    const raw = field as ConfigFormFieldDto & { stretchcontrol?: unknown };
    const merged: ConfigFormFieldDto =
      typeof field.stretchControl === "boolean"
        ? field
        : typeof raw.stretchcontrol === "boolean"
          ? { ...field, stretchControl: raw.stretchcontrol }
          : field;
    return normalizeField(merged);
  });
}

function fieldUsesStretchLayout(field: ConfigFormFieldDto): boolean {
  if (field.inputType === "folder") {
    return true;
  }
  if (parseSettingsFormEditorKind(field.formEditor) === SettingsFormEditorKind.ProcessNames) {
    return true;
  }
  if (parseSettingsFormEditorKind(field.formEditor) === SettingsFormEditorKind.FilterItems) {
    return true;
  }
  if (parseSettingsFormEditorKind(field.formEditor) === SettingsFormEditorKind.FileMenuPaths) {
    return true;
  }
  return field.stretchControl === true;
}

function stretchControlClass(field: ConfigFormFieldDto): string {
  return fieldUsesStretchLayout(field) ? "settings-control-stretch" : "";
}

function cloneFormsByConfigId(cache: Record<string, FormsCacheEntry>): Record<string, FormsCacheEntry> {
  return structuredClone(cache);
}

/** Compare form caches by config id and field key/value only (order-insensitive per config). */
function formsCacheEqual(
  a: Record<string, FormsCacheEntry>,
  b: Record<string, FormsCacheEntry>
): boolean {
  const ids = new Set([...Object.keys(a), ...Object.keys(b)]);
  for (const id of ids) {
    const ea = a[id];
    const eb = b[id];
    if (!ea || !eb) {
      return false;
    }
    if (ea.configLabel !== eb.configLabel) {
      return false;
    }
    const mapA = new Map(ea.fields.map((f) => [f.key, f.value]));
    const mapB = new Map(eb.fields.map((f) => [f.key, f.value]));
    if (mapA.size !== mapB.size) {
      return false;
    }
    for (const [k, v] of mapA) {
      if (mapB.get(k) !== v) {
        return false;
      }
    }
  }
  return true;
}

/** Clamp a settings number for persist (matches buildConfigValues / server NumEditor bounds). */
export function clampSettingsNumberValue(
  raw: string | number,
  min: number | null | undefined,
  max: number | null | undefined,
  fallback: number
): number {
  const parsed = typeof raw === "number" ? raw : Number(raw);
  if (!Number.isFinite(parsed)) {
    return fallback;
  }
  let n = Math.round(parsed);
  const lo = typeof min === "number" && Number.isFinite(min) ? min : Number.MIN_SAFE_INTEGER;
  const hi = typeof max === "number" && Number.isFinite(max) ? max : Number.MAX_SAFE_INTEGER;
  return Math.max(lo, Math.min(hi, n));
}

/**
 * True when the browser InputEvent looks like keyboard/IME editing.
 * Spinner / step clicks usually use empty inputType (or stepUp/stepDown) and should commit immediately.
 */
export function shouldDeferSettingsNumberCommit(nativeEvent: Event): boolean {
  if (!(nativeEvent instanceof InputEvent)) {
    return true;
  }
  const t = nativeEvent.inputType;
  if (!t) {
    return false;
  }
  if (t === "stepUp" || t === "stepDown" || t === "insertReplacementText") {
    return false;
  }
  return (
    t === "insertText"
    || t.startsWith("delete")
    || t.includes("Composition")
    || t === "insertFromPaste"
    || t === "insertFromDrop"
    || t === "insertFromYank"
    || t === "historyUndo"
    || t === "historyRedo"
  );
}

export function buildConfigValues(sourceFields: ConfigFormFieldDto[]): Record<string, boolean | number | string | null> {
  const values: Record<string, boolean | number | string | null> = {};
  for (const field of sourceFields) {
    if (field.inputType === "number") {
      const current = typeof field.value === "number" ? field.value : Number(field.value ?? 0);
      values[field.key] = clampSettingsNumberValue(current, field.min, field.max, 0);
    } else {
      values[field.key] = field.value;
    }
  }
  return values;
}

/** Native folder/image pick responses may use camelCase or PascalCase depending on serializer settings. */
function readNativePickPath(res: { path?: string | null; Path?: string | null }): string {
  const raw = res.path ?? res.Path;
  return typeof raw === "string" ? raw.trim() : "";
}

export function patchFormFieldValue(
  cache: Record<string, FormsCacheEntry>,
  configId: string,
  fieldKey: string,
  value: boolean | number | string | null
): { next: Record<string, FormsCacheEntry>; fields: ConfigFormFieldDto[] } | null {
  const entry = cache[configId];
  if (!entry) {
    return null;
  }

  const fields = entry.fields.map((f) => (f.key === fieldKey ? { ...f, value } : f));
  const next = {
    ...cache,
    [configId]: {
      ...entry,
      fields
    }
  };
  return { next, fields };
}

function patchFormFieldValues(
  cache: Record<string, FormsCacheEntry>,
  configId: string,
  patch: Readonly<Record<string, boolean | number | string | null>>
): { next: Record<string, FormsCacheEntry>; fields: ConfigFormFieldDto[] } | null {
  const entry = cache[configId];
  if (!entry) {
    return null;
  }

  const patchKeys = new Set(Object.keys(patch));
  const fields = entry.fields.map((field) =>
    patchKeys.has(field.key) ? { ...field, value: patch[field.key] ?? field.value } : field
  );
  const next = {
    ...cache,
    [configId]: {
      ...entry,
      fields
    }
  };
  return { next, fields };
}

type SettingsSaveNotice = {
  tone: "ok" | "warn";
  text: string;
};

export function buildSettingsSaveNotice(messages: ConfigFormMessageDto[]): SettingsSaveNotice | null {
  const normalized = (messages ?? [])
    .map((m) => String(m?.text ?? "").trim())
    .filter(Boolean);
  if (normalized.length === 0) {
    return null;
  }

  const tone = (messages ?? []).some((m) => String(m?.level ?? "").toLowerCase() === "warning")
    ? "warn"
    : "ok";

  return {
    tone,
    text: normalized.join("；")
  };
}

function fieldMatchesQuery(needleLower: string, field: ConfigFormFieldDto, configLabel: string): boolean {
  if (!needleLower) {
    return true;
  }

  const haystacks: string[] = [
    configLabel,
    field.group,
    field.key,
    field.label,
    field.description
  ];

  if (field.inputType === "enum") {
    for (const it of normalizeEnumSelectionItems(field)) {
      haystacks.push(it.key, it.name, it.des);
    }
  }

  return haystacks.some((h) => h && String(h).toLowerCase().includes(needleLower));
}

/** Hook for custom / complex editors: return non-null to replace default control (browse + search share this). */
function tryResolveCustomFieldEditor(ctx: {
  configId: string;
  field: ConfigFormFieldDto;
  connected: boolean;
  folderPickingComposite: string | null;
  onChange: (value: boolean | number | string | null) => void;
  onPickFolder: (currentPath: string) => void;
  onPickImageFile: (currentPath: string) => void;
  patchFields: (patch: Record<string, boolean | number | string | null>) => void;
}): JSX.Element | null {
  if (ctx.configId === "clip" && ctx.field.key === "PlainTextPasteByDefault") {
    return (
      <SettingsRichTextMode
        name={`settings-${ctx.configId}-${ctx.field.key}`}
        value={ctx.field.value === true}
        disabled={!ctx.connected}
        onChange={ctx.onChange}
      />
    );
  }

  if (isPanelStyleField(ctx.configId, ctx.field.key)) {
    return (
      <PanelStylePicker
        value={typeof ctx.field.value === "string" ? ctx.field.value : String(ctx.field.value ?? "")}
        onChange={(next) => {
          ctx.patchFields({ [ctx.field.key]: next });
        }}
        ariaLabel={ctx.field.label}
      />
    );
  }

  if (isUiThemeModeField(ctx.configId, ctx.field.key)) {
    return (
      <SettingsThemeModePicker
        value={typeof ctx.field.value === "string" ? ctx.field.value : String(ctx.field.value ?? "")}
        onChange={(next) => {
          ctx.patchFields({ [ctx.field.key]: next });
        }}
        ariaLabel={ctx.field.label}
      />
    );
  }

  return null;
}

function imageFilePickComposite(configId: string, fieldKey: string): string {
  return `${configId}::${fieldKey}::imagefile`;
}

/**
 * Number settings must not persist mid-edit (e.g. typing 5000 applies "5" via autosave
 * and MaxItemSize cleanup permanently drops history). Draft locally while typing;
 * commit on blur/Enter, or immediately for spinner/step interactions.
 */
function SettingsNumberField(props: {
  className: string;
  value: number;
  min?: number | null;
  max?: number | null;
  step?: number;
  ariaLabel: string;
  onCommit: (value: number) => void;
}): JSX.Element {
  const { className, value, min, max, step, ariaLabel, onCommit } = props;
  const inputRef = useRef<HTMLInputElement>(null);
  const focusedRef = useRef(false);
  const [draft, setDraft] = useState(() => String(value));
  const draftRef = useRef(draft);
  draftRef.current = draft;
  const valueRef = useRef(value);
  valueRef.current = value;
  const commitRef = useRef<(raw: string) => void>(() => undefined);

  useEffect(() => {
    if (!focusedRef.current) {
      setDraft(String(value));
    }
  }, [value]);

  const commit = useCallback(
    (raw: string) => {
      const next = clampSettingsNumberValue(raw, min, max, valueRef.current);
      setDraft(String(next));
      if (next !== valueRef.current) {
        onCommit(next);
      }
    },
    [min, max, onCommit]
  );
  commitRef.current = commit;

  // Focused number inputs: Chromium wheel steps the value AND scrolls the page.
  // React onWheel is often passive, so use a non-passive listener: block scroll, step manually.
  useEffect(() => {
    const el = inputRef.current;
    if (!el) {
      return undefined;
    }

    const onWheel = (e: WheelEvent) => {
      if (document.activeElement !== el) {
        return;
      }

      e.preventDefault();
      e.stopPropagation();

      if (el.disabled || el.readOnly || e.deltaY === 0) {
        return;
      }

      const stepSize = typeof step === "number" && Number.isFinite(step) && step !== 0 ? Math.abs(step) : 1;
      const direction = e.deltaY < 0 ? 1 : -1;
      const base = clampSettingsNumberValue(draftRef.current, min, max, valueRef.current);
      commitRef.current(String(base + direction * stepSize));
    };

    el.addEventListener("wheel", onWheel, { passive: false });
    return () => {
      el.removeEventListener("wheel", onWheel);
    };
  }, [min, max, step]);

  return (
    <input
      ref={inputRef}
      className={className}
      type="number"
      min={min ?? undefined}
      max={max ?? undefined}
      step={step ?? 1}
      value={draft}
      aria-label={ariaLabel}
      onFocus={() => {
        focusedRef.current = true;
      }}
      onChange={(e) => {
        const raw = e.target.value;
        setDraft(raw);
        if (!shouldDeferSettingsNumberCommit(e.nativeEvent)) {
          commit(raw);
        }
      }}
      onBlur={(e) => {
        focusedRef.current = false;
        commit(e.currentTarget.value);
      }}
      onKeyDown={(e) => {
        if (e.key === "Enter") {
          e.currentTarget.blur();
        }
      }}
    />
  );
}

/** Preset chips + optional custom number (used by MaxItemSize and similar). */
function SettingsNumberPresetsField(props: {
  className: string;
  value: number;
  presets: number[];
  min?: number | null;
  max?: number | null;
  step?: number;
  ariaLabel: string;
  onCommit: (value: number) => void;
}): JSX.Element {
  const { className, value, presets, min, max, step, ariaLabel, onCommit } = props;
  const isPreset = presets.includes(value);
  const [customMode, setCustomMode] = useState(!isPreset);

  useEffect(() => {
    if (presets.includes(value)) {
      setCustomMode(false);
    }
  }, [value, presets]);

  return (
    <div className="settings-number-presets" role="group" aria-label={ariaLabel}>
      <div className="settings-number-presets-chips">
        {presets.map((preset) => {
          const selected = !customMode && value === preset;
          return (
            <button
              key={preset}
              type="button"
              className={`settings-number-preset-chip${selected ? " is-selected" : ""}`}
              aria-pressed={selected}
              onClick={() => {
                setCustomMode(false);
                onCommit(preset);
              }}
            >
              {preset}
            </button>
          );
        })}
        <button
          type="button"
          className={`settings-number-preset-chip${customMode ? " is-selected" : ""}`}
          aria-pressed={customMode}
          onClick={() => setCustomMode(true)}
        >
          自定义
        </button>
      </div>
      {customMode ? (
        <SettingsNumberField
          className={className}
          value={value}
          min={min}
          max={max}
          step={step}
          ariaLabel={`${ariaLabel}（自定义）`}
          onCommit={onCommit}
        />
      ) : null}
    </div>
  );
}

function SettingsSliderField(props: {
  value: number;
  min: number;
  max: number;
  step: number;
  ariaLabel: string;
  stretchClass?: string;
  onCommit: (value: number) => void;
}): JSX.Element {
  const { value, min, max, step, ariaLabel, stretchClass, onCommit } = props;
  const inputRef = useRef<HTMLInputElement>(null);
  const valueRef = useRef(value);
  valueRef.current = value;
  const onCommitRef = useRef(onCommit);
  onCommitRef.current = onCommit;

  useEffect(() => {
    const el = inputRef.current;
    if (!el) {
      return undefined;
    }

    const onWheel = (e: WheelEvent) => {
      if (document.activeElement !== el) {
        return;
      }

      e.preventDefault();
      e.stopPropagation();
      if (el.disabled || e.deltaY === 0) {
        return;
      }

      const direction = e.deltaY < 0 ? 1 : -1;
      const next = clampSettingsNumberValue(valueRef.current + direction * step, min, max, valueRef.current);
      if (next !== valueRef.current) {
        onCommitRef.current(next);
      }
    };

    el.addEventListener("wheel", onWheel, { passive: false });
    return () => {
      el.removeEventListener("wheel", onWheel);
    };
  }, [min, max, step]);

  return (
    <div
      className={["settings-slider-row", stretchClass ? "settings-slider-row--stretch" : ""]
        .filter(Boolean)
        .join(" ")}
    >
      <input
        ref={inputRef}
        type="range"
        className="settings-control-slider"
        min={min}
        max={max}
        step={step}
        value={value}
        aria-label={ariaLabel}
        onChange={(e) => {
          onCommit(clampSettingsNumberValue(e.target.value, min, max, value));
        }}
      />
      <span className="settings-slider-value" aria-hidden="true">
        {value}
      </span>
    </div>
  );
}

type SettingFieldEditorProps = {
  configId: string;
  field: ConfigFormFieldDto;
  connected: boolean;
  folderPickingComposite: string | null;
  imageFilePickingComposite: string | null;
  onChange: (value: boolean | number | string | null) => void;
  patchFields: (patch: Record<string, boolean | number | string | null>) => void;
  onPickFolder: (currentPath: string) => void;
  onPickImageFile: (currentPath: string) => void;
};

function SettingsHotkeyEditor(props: {
  value: string;
  onChange: (value: string) => void;
  ariaLabel: string;
  stretchClass: string;
}): JSX.Element {
  const { value, onChange, ariaLabel, stretchClass } = props;
  const [recording, setRecording] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);

  const displayValue = formatHotkeyDisplay(value) || value;

  useEffect(() => {
    if (!recording) {
      return undefined;
    }

    const onKeyDown = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape") {
        setRecording(false);
        return;
      }

      const chord = hotkeyFromKeyboardEvent(e);
      if (chord) {
        onChange(normalizeHotkeyChord(chord));
        setRecording(false);
      }
    };

    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [recording, onChange]);

  useEffect(() => {
    if (recording) {
      inputRef.current?.focus();
    }
  }, [recording]);

  const sc = stretchClass;
  return (
    <div className={["settings-hotkey-row", sc === "settings-control-stretch" ? "settings-hotkey-row--stretch" : ""]
      .filter(Boolean)
      .join(" ")}>
      <input
        ref={inputRef}
        className={["settings-control-input", "settings-hotkey-input", sc].filter(Boolean).join(" ")}
        type="text"
        readOnly
        spellCheck={false}
        autoComplete="off"
        placeholder="点击后按下快捷键"
        value={recording ? "按下快捷键…" : displayValue}
        onFocus={() => setRecording(true)}
        onClick={() => setRecording(true)}
        onBlur={() => setRecording(false)}
        aria-label={ariaLabel}
      />
      <button
        type="button"
        className="settings-hotkey-clear"
        disabled={!value.trim()}
        title="清除快捷键"
        aria-label={`清除${ariaLabel}`}
        onMouseDown={(e) => e.preventDefault()}
        onClick={() => {
          onChange("");
          setRecording(false);
        }}
      >
        清除
      </button>
    </div>
  );
}

function SettingsColorEditor(props: {
  value: string;
  onChange: (value: string) => void;
  ariaLabel: string;
  stretchClass: string;
}): JSX.Element {
  const { value, onChange, ariaLabel, stretchClass } = props;
  const parsed = parseWpfColorHex(value);
  const htmlHex = parsed ? rgbToHtmlHex(parsed.r, parsed.g, parsed.b) : "#ffffff";

  return (
    <div className={["settings-color-editor", stretchClass === "settings-control-stretch" ? "settings-color-editor--stretch" : ""]
      .filter(Boolean)
      .join(" ")}>
      <input
        type="color"
        className="settings-color-swatch"
        value={htmlHex}
        onChange={(e) => onChange(mergeHtmlColorIntoArgb(value, e.target.value))}
        aria-label={ariaLabel}
      />
      <input
        className={["settings-control-input", "settings-color-text", stretchClass].filter(Boolean).join(" ")}
        type="text"
        spellCheck={false}
        autoComplete="off"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        onBlur={(e) => {
          const p = parseWpfColorHex(e.target.value);
          if (p) {
            onChange(formatWpfColorArgb(p));
          }
        }}
        aria-label={`${ariaLabel}（#AARRGGBB）`}
      />
    </div>
  );
}

export function SettingFieldEditor(props: SettingFieldEditorProps): JSX.Element {
  const {
    configId,
    field,
    connected,
    folderPickingComposite,
    imageFilePickingComposite,
    onChange,
    patchFields,
    onPickFolder,
    onPickImageFile
  } = props;

  const custom = tryResolveCustomFieldEditor({
    configId,
    field,
    connected,
    folderPickingComposite,
    onChange,
    onPickFolder,
    onPickImageFile,
    patchFields
  });
  if (custom) {
    return custom;
  }

  if (configId === "menu_global" && field.key === "VisibleCategories") {
    return <SuperMenuCategoryPicker language={field.label === "Visible categories" ? "en" : "zh"}
      value={String(field.value ?? "")} onChange={onChange} />;
  }

  if (field.inputType === "boolean") {
    const checked = Boolean(field.value);
    return (
      <button
        type="button"
        role="switch"
        aria-checked={checked}
        aria-label={field.label}
        className={`settings-switch ${checked ? "is-on" : ""}`}
        onClick={() => onChange(!checked)}
      >
        <span className="settings-switch-thumb" aria-hidden="true" />
      </button>
    );
  }

  if (parseSettingsFormEditorKind(field.formEditor) === SettingsFormEditorKind.Slider) {
    const sc = stretchControlClass(field);
    const min = typeof field.min === "number" && Number.isFinite(field.min) ? field.min : 0;
    const max = typeof field.max === "number" && Number.isFinite(field.max) ? field.max : 100;
    const step =
      typeof field.step === "number" && Number.isFinite(field.step) && field.step !== 0
        ? field.step
        : 1;
    const committed =
      typeof field.value === "number" ? field.value : Number(field.value ?? min);
    const value = clampSettingsNumberValue(committed, min, max, min);
    return (
      <SettingsSliderField
        min={min}
        max={max}
        step={step}
        value={value}
        ariaLabel={field.label}
        stretchClass={sc || undefined}
        onCommit={(next) => onChange(next)}
      />
    );
  }

  if (
    field.inputType === "number"
    && parseSettingsFormEditorKind(field.formEditor) === SettingsFormEditorKind.NumberPresets
  ) {
    const sc = stretchControlClass(field);
    const committed =
      typeof field.value === "number" ? field.value : Number(field.value ?? 0);
    const presets = (field.presets ?? [])
      .map((n) => Math.round(Number(n)))
      .filter((n) => Number.isFinite(n) && n > 0);
    return (
      <SettingsNumberPresetsField
        className={["settings-control-input", sc].filter(Boolean).join(" ")}
        min={field.min}
        max={field.max}
        step={field.step ?? 1}
        value={committed}
        presets={presets.length > 0 ? presets : [25, 100, 500, 9999]}
        ariaLabel={field.label}
        onCommit={(next) => onChange(next)}
      />
    );
  }

  if (field.inputType === "number") {
    const sc = stretchControlClass(field);
    const committed =
      typeof field.value === "number" ? field.value : Number(field.value ?? 0);
    return (
      <SettingsNumberField
        className={["settings-control-input", sc].filter(Boolean).join(" ")}
        min={field.min}
        max={field.max}
        step={field.step ?? 1}
        value={committed}
        ariaLabel={field.label}
        onCommit={(next) => onChange(next)}
      />
    );
  }

  if (field.inputType === "enum") {
    const options = normalizeEnumSelectionItems(field);
    const sc = stretchControlClass(field);
    return (
      <SettingsEnumPicker
        value={typeof field.value === "string" ? field.value : String(field.value ?? "")}
        options={options}
        onChange={(next) => onChange(next)}
        ariaLabel={field.label}
        stretchClass={sc}
      />
    );
  }

  if (field.inputType === "folder") {
    const pathValue = typeof field.value === "string" ? field.value : String(field.value ?? "");
    const picking = folderPickingComposite === folderPickComposite(configId, field.key);
    const sc = stretchControlClass(field);
    return (
      <div className={["settings-folder-row", sc ? "settings-folder-row--stretch" : ""].filter(Boolean).join(" ")}>
        <input
          className={["settings-control-input", sc].filter(Boolean).join(" ")}
          type="text"
          autoComplete="off"
          spellCheck={false}
          placeholder="例如 D:\\ClipData"
          value={pathValue}
          onChange={(e) => onChange(e.target.value)}
          aria-label={field.label}
        />
        <button
          type="button"
          className="settings-folder-browse"
          disabled={picking || !connected}
          onClick={() => onPickFolder(pathValue)}
        >
          {picking ? "选择中…" : "浏览…"}
        </button>
      </div>
    );
  }

  switch (parseSettingsFormEditorKind(field.formEditor)) {
    case SettingsFormEditorKind.Color: {
      const sc = stretchControlClass(field);
      const textValue = typeof field.value === "string" ? field.value : String(field.value ?? "");
      return (
        <SettingsColorEditor
          value={textValue}
          onChange={onChange}
          ariaLabel={field.label}
          stretchClass={sc}
        />
      );
    }
    case SettingsFormEditorKind.Hotkey: {
      const sc = stretchControlClass(field);
      const textValue = typeof field.value === "string" ? field.value : String(field.value ?? "");
      return (
        <SettingsHotkeyEditor
          value={textValue}
          onChange={(v) => onChange(normalizeHotkeyChord(v))}
          ariaLabel={field.label}
          stretchClass={sc}
        />
      );
    }
    case SettingsFormEditorKind.ImageFile: {
      const pathValue = typeof field.value === "string" ? field.value : String(field.value ?? "");
      const picking = imageFilePickingComposite === imageFilePickComposite(configId, field.key);
      const sc = stretchControlClass(field);
      return (
        <div className={["settings-folder-row", sc ? "settings-folder-row--stretch" : ""].filter(Boolean).join(" ")}>
          <input
            className={["settings-control-input", sc].filter(Boolean).join(" ")}
            type="text"
            autoComplete="off"
            spellCheck={false}
            placeholder="选择本地图片路径，留空表示不使用背景图"
            value={pathValue}
            onChange={(e) => onChange(e.target.value)}
            aria-label={field.label}
          />
          <button
            type="button"
            className="settings-folder-browse"
            disabled={picking || !connected}
            onClick={() => onPickImageFile(pathValue)}
          >
            {picking ? "选择中…" : "浏览…"}
          </button>
          <button
            type="button"
            className="settings-folder-browse"
            disabled={!pathValue.trim() || !connected}
            onClick={() => onChange("")}
            title="清除背景图"
          >
            清除
          </button>
        </div>
      );
    }
    case SettingsFormEditorKind.ProcessNames: {
      const sc = stretchControlClass(field);
      const textValue = typeof field.value === "string" ? field.value : String(field.value ?? "");
      return (
        <SettingsProcessNamesEditor
          value={textValue}
          onChange={(v) => onChange(v)}
          ariaLabel={field.label}
          stretchClass={sc}
          connected={connected}
        />
      );
    }
    case SettingsFormEditorKind.FilterItems: {
      const textValue = typeof field.value === "string" ? field.value : String(field.value ?? "");
      return (
        <SettingsFilterTabsEditor
          value={textValue}
          onChange={(v) => onChange(v)}
          ariaLabel={field.label}
        />
      );
    }
    case SettingsFormEditorKind.FileMenuPaths: {
      const sc = stretchControlClass(field);
      const textValue = typeof field.value === "string" ? field.value : String(field.value ?? "");
      return (
        <FileMenuPathsEditor
          value={textValue}
          onChange={(v) => onChange(v)}
          ariaLabel={field.label}
          stretchClass={sc}
          density="settings"
        />
      );
    }
    case SettingsFormEditorKind.Default:
    default:
      break;
  }

  const sc = stretchControlClass(field);
  return (
    <input
      className={["settings-control-input", sc].filter(Boolean).join(" ")}
      type="text"
      value={typeof field.value === "string" ? field.value : String(field.value ?? "")}
      onChange={(e) => onChange(e.target.value)}
      aria-label={field.label}
    />
  );
}

type SettingsItemRowProps = {
  rowId: string;
  field: ConfigFormFieldDto;
  /** Optional badge / accessory rendered flush right of the title label (same row). */
  titleAccessory?: ReactNode;
  children: JSX.Element;
};

/** Server catalog id for global settings (SettingsFormFacade: global / GlobalConfig). */
const GLOBAL_SETTINGS_CONFIG_ID = "global";
/** Settings catalog id for GlobalMenuConfig (SettingsFormFacade: menu_global). */
const SUPER_MENU_SETTINGS_CONFIG_ID = "menu_global";
export const RUN_AS_ADMINISTRATOR_FIELD_KEY = "RunAsAdministrator";

/** Preferred left-nav order when the API returns configs in an arbitrary sequence. */
const SETTINGS_CATALOG_ORDER: readonly string[] = [
  "clip",
  TRIGGER_SETTINGS_CONFIG_ID,
  GLOBAL_SETTINGS_CONFIG_ID,
  "quickPaste",
  "mobileSync",
  "panel",
  SUPER_MENU_SETTINGS_CONFIG_ID,
  "menu_file",
  USER_SETTINGS_CONFIG_ID,
  "textAction",
  "dataLocation"
];

/** Catalog entries that use dedicated pages, not SettingsFormFacade field schemas. */
const FORMLESS_SETTINGS_CONFIG_IDS = new Set(["textAction", "dataLocation", "mobileSync"]);

function isQuickPasteSelectionMemorySecondsVisible(
  configId: string,
  fieldKey: string,
  formsByConfigId: Record<string, FormsCacheEntry>
): boolean {
  if (configId !== "quickPaste" || fieldKey !== "SelectionMemorySeconds") {
    return true;
  }

  const rememberField = formsByConfigId[configId]?.fields.find((f) => f.key === "RememberSelection");
  return rememberField?.inputType === "boolean" ? rememberField.value === true : true;
}

// The fallback host keeps startup options on Home.
function browseLabel(id: string, label: string): string {
  const lang = /[一-龥]/.test(label) ? 0 : 1;
  return id === "global" ? ["外观与语言", "Theme & language"][lang] : settingsPageLabel(id, label, lang);
}

function sortSettingsCatalog(configs: ConfigCatalogItemDto[]): ConfigCatalogItemDto[] {
  const orderIndex = new Map(SETTINGS_CATALOG_ORDER.map((id, i) => [id, i]));
  return [...configs].sort((a, b) => {
    const ai = orderIndex.get(a.id) ?? 999;
    const bi = orderIndex.get(b.id) ?? 999;
    if (ai !== bi) {
      return ai - bi;
    }
    return a.label.localeCompare(b.label, "zh-CN");
  });
}

type HostElevationStatus = "loading" | "elevated" | "standard" | "unknown";

export function HostElevationBadge(props: {
  status: HostElevationStatus;
  /** When status is "standard", explains DEBUG cold-start policy (hover). */
  standardDetailTitle?: string;
}): JSX.Element {
  const { status, standardDetailTitle } = props;
  if (status === "loading") {
    return (
      <span
        className="settings-elevation-badge settings-elevation-badge--pending"
        aria-busy="true"
        title="正在检测当前进程是否以管理员身份运行…"
      >
        …
      </span>
    );
  }
  if (status === "unknown") {
    return (
      <span className="settings-elevation-badge settings-elevation-badge--pending" title="无法连接宿主进程，状态未知">
        —
      </span>
    );
  }
  if (status === "elevated") {
    return (
      <span
        className="settings-elevation-badge settings-elevation-badge--elevated"
        title="当前 ClipHost 进程已提升为管理员令牌"
      >
        已提权
      </span>
    );
  }
  return (
    <span
      className="settings-elevation-badge settings-elevation-badge--standard"
      title={
        standardDetailTitle?.trim() ||
        "当前 ClipHost 进程为标准用户权限（未提升管理员）"
      }
    >
      未提权
    </span>
  );
}

export function SettingsItemRow(props: SettingsItemRowProps): JSX.Element {
  const { rowId, field, titleAccessory, children } = props;
  const description = field.description?.trim() ?? "";
  const inlineDescription = description.length <= 48 && !description.includes("\n");

  return (
    <article id={rowId} className="settings-setting-row">
      <div className="settings-setting-stack-top">
        <div className="settings-setting-title-col">
          <div className="settings-setting-title-inner">
            <div className="settings-setting-title">{field.label}</div>
            {description && !inlineDescription ? <SettingsFieldHelpHint label={field.label} description={description} /> : null}
            {titleAccessory}
          </div>
          {description && inlineDescription ? <div className="settings-setting-desc">{description}</div> : null}
        </div>
        <div className="settings-setting-control">{children}</div>
      </div>
    </article>
  );
}

export function SettingsPage(): JSX.Element {
  return (
    <Routes>
      <Route index element={<SettingsLayout />} />
      <Route path="mobileSync" element={MOBILE_SYNC_UI_VISIBLE ? <SettingsLayout /> : <Navigate to="/settings/global" replace />} />
      <Route path="explorer" element={<Navigate to="/settings/user" replace />} />
      <Route path="menu_window" element={<Navigate to="/settings/menu_global" replace />} />
      <Route path=":configId" element={<SettingsLayout />} />
      <Route path="*" element={<Navigate to="/settings" replace />} />
    </Routes>
  );
}

export type SettingsLayoutProps = {
  /** Route prefix for category tabs, default clipboard settings tree. */
  routeBase?: string;
  /** Super-panel host compact shell (see PanelHostSettingsPage). */
  embedInPanelHost?: boolean;
  /** Main window host shell (see MainHostSettingsPage). */
  embedInMainHost?: boolean;
};

export function SettingsLayout({
  routeBase = "/settings",
  embedInPanelHost = false,
  embedInMainHost = false
}: SettingsLayoutProps): JSX.Element {
  const embedInHostShell = embedInPanelHost || embedInMainHost;
  const navigate = useNavigate();
  const location = useLocation();
  const { configId: routeConfigId } = useParams<{ configId: string }>();
  const settingsConfigPath = useCallback(
    (configId: string) => `${routeBase}/${configId}`,
    [routeBase]
  );
  const [connected, setConnected] = useState(true);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [savedAt, setSavedAt] = useState("");
  const [saveNotice, setSaveNotice] = useState<SettingsSaveNotice | null>(null);
  const [maxItemSizeConfirm, setMaxItemSizeConfirm] = useState<{
    next: number;
    excess: number;
  } | null>(null);
  const [configs, setConfigs] = useState<ConfigCatalogItemDto[]>([]);
  const [formsByConfigId, setFormsByConfigId] = useState<Record<string, FormsCacheEntry>>({});
  const [localSearchQuery, setLocalSearchQuery] = useState("");
  const [mainHostSearchQuery, setMainHostSearchQueryState] = useState(() => getMainHostSearchQuery());
  const searchQuery = embedInMainHost ? mainHostSearchQuery : localSearchQuery;
  const setSearchQuery = embedInMainHost ? setMainHostSearchQuery : setLocalSearchQuery;
  /** During search: narrow results to this config; null = all matching configs, no tab selected. */
  const [searchScopeConfigId, setSearchScopeConfigId] = useState<string | null>(null);
  const [folderPickingComposite, setFolderPickingComposite] = useState<string | null>(null);
  const [imageFilePickingComposite, setImageFilePickingComposite] = useState<string | null>(null);
  const folderPickingCompositeRef = useRef<string | null>(null);
  const imageFilePickingCompositeRef = useRef<string | null>(null);
  const [dirtyBump, setDirtyBump] = useState(0);
  const [hostElevationStatus, setHostElevationStatus] = useState<HostElevationStatus>("loading");
  const [hostElevationStandardTitle, setHostElevationStandardTitle] = useState<string | undefined>(undefined);

  const dirtyConfigIdsRef = useRef<Set<string>>(new Set());
  const editRevisionsRef = useRef<Record<string, number>>({});
  const loadingRef = useRef(false);
  const savingRef = useRef(false);
  const formsByConfigIdRef = useRef<Record<string, FormsCacheEntry>>({});
  /** Last server-backed form state (after load or successful save). */
  const persistedFormsSnapshotRef = useRef<Record<string, FormsCacheEntry>>({});
  /** Snapshot after catalog hydrate for current route; undo restores to this until next hydrate / category switch. */
  const sessionUndoBaselineRef = useRef<Record<string, FormsCacheEntry>>({});
  const autoSaveThrottleTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  /** Timestamp of last leading/trailing auto-save scheduling hop (ms); 0 = next edit may save immediately. */
  const lastThrottledAutoSaveAtRef = useRef(0);
  const saveAllDirtyRef = useRef<() => Promise<void>>(async () => {});
  const scheduleThrottledAutoSaveRef = useRef<() => void>(() => {});
  const flushSaveNowRef = useRef<() => void>(() => {});
  const lastRouteConfigIdRef = useRef<string | undefined>(routeConfigId);
  const activeConfigIdRef = useRef("");
  const hydrationGenerationRef = useRef(0);
  const routeLoadGenerationRef = useRef(0);
  const formLoadPromisesRef = useRef<Map<string, Promise<FormsCacheEntry>>>(new Map());

  const cancelPendingAutoSaveTimer = useCallback((): void => {
    if (autoSaveThrottleTimerRef.current != null) {
      clearTimeout(autoSaveThrottleTimerRef.current);
      autoSaveThrottleTimerRef.current = null;
    }
  }, []);

  const scheduleThrottledAutoSave = useCallback((): void => {
    const now = Date.now();
    const elapsed = now - lastThrottledAutoSaveAtRef.current;

    if (elapsed >= SETTINGS_AUTO_SAVE_THROTTLE_MS) {
      cancelPendingAutoSaveTimer();
      lastThrottledAutoSaveAtRef.current = now;
      queueMicrotask(() => void saveAllDirtyRef.current());
      return;
    }

    if (autoSaveThrottleTimerRef.current != null) {
      return;
    }

    const delay = SETTINGS_AUTO_SAVE_THROTTLE_MS - elapsed;
    autoSaveThrottleTimerRef.current = window.setTimeout(() => {
      autoSaveThrottleTimerRef.current = null;
      lastThrottledAutoSaveAtRef.current = Date.now();
      void saveAllDirtyRef.current();
    }, delay);
  }, [cancelPendingAutoSaveTimer]);

  useEffect(() => {
    scheduleThrottledAutoSaveRef.current = scheduleThrottledAutoSave;
  }, [scheduleThrottledAutoSave]);

  const flushSaveNow = useCallback((): void => {
    if (folderPickingCompositeRef.current || imageFilePickingCompositeRef.current) {
      return;
    }
    cancelPendingAutoSaveTimer();
    lastThrottledAutoSaveAtRef.current = 0;
    void saveAllDirtyRef.current();
  }, [cancelPendingAutoSaveTimer]);

  useEffect(() => {
    flushSaveNowRef.current = flushSaveNow;
  }, [flushSaveNow]);

  const refreshHostElevation = useCallback(async (): Promise<void> => {
    try {
      const h = await clipApi.health();
      if (typeof h.processElevated === "boolean") {
        setHostElevationStatus(h.processElevated ? "elevated" : "standard");
      } else {
        setHostElevationStatus("unknown");
      }
      if (h.coldStartElevationSuppressed) {
        setHostElevationStandardTitle(
          "DEBUG 构建默认不做冷启动提权。已勾选「以管理员身份运行」时：设置环境变量 CEA_CLIPHOST_ALLOW_DEBUG_ELEVATION=1 后重启本进程，或改用 Release；亦可右键「以管理员身份运行」启动 ClipHost。令牌检测仍以进程实际提升为准。"
        );
      } else {
        setHostElevationStandardTitle(undefined);
      }
    } catch {
      setHostElevationStatus("unknown");
      setHostElevationStandardTitle(undefined);
    }
  }, []);

  useEffect(() => {
    void refreshHostElevation();
  }, [refreshHostElevation]);

  useEffect(() => {
    const onVisibility = (): void => {
      if (document.visibilityState === "visible") {
        void refreshHostElevation();
      }
    };
    const onFocus = (): void => {
      void refreshHostElevation();
    };
    document.addEventListener("visibilitychange", onVisibility);
    window.addEventListener("focus", onFocus);
    return () => {
      document.removeEventListener("visibilitychange", onVisibility);
      window.removeEventListener("focus", onFocus);
    };
  }, [refreshHostElevation]);

  useEffect(() => {
    formsByConfigIdRef.current = formsByConfigId;
  }, [formsByConfigId]);

  useEffect(() => {
    loadingRef.current = loading;
    // A category switch may still be loading when a delayed save completes.
    // Resume its remaining draft once loading ends, even if that timer expired.
    if (!loading && !savingRef.current && dirtyConfigIdsRef.current.size > 0) {
      scheduleThrottledAutoSaveRef.current();
    }
  }, [loading]);

  useEffect(() => {
    savingRef.current = saving;
  }, [saving]);

  const activeConfigId = useMemo(() => {
    if (routeConfigId && configs.some((c) => c.id === routeConfigId)) {
      return routeConfigId;
    }
    return configs[0]?.id ?? "";
  }, [routeConfigId, configs]);

  useEffect(() => {
    activeConfigIdRef.current = activeConfigId;
  }, [activeConfigId]);

  useEffect(() => {
    if (!embedInMainHost) {
      return;
    }
    return subscribeMainHostSearchQuery(setMainHostSearchQueryState);
  }, [embedInMainHost]);

  useEffect(() => {
    if (!embedInMainHost || configs.length === 0) {
      return;
    }
    publishMainHostSettingsCatalog(
      configs
        .filter((cfg) => cfg.id !== "dataLocation")
        .map((cfg) => cfg.id)
    );
  }, [embedInMainHost, configs, settingsConfigPath]);

  const activeEntry = activeConfigId ? formsByConfigId[activeConfigId] : undefined;
  const originalLabel = activeEntry?.configLabel ?? configs.find((config) => config.id === activeConfigId)?.label ?? "设置";
  const selectedConfigLabel = browseLabel(activeConfigId, originalLabel);
  const languageIndex = /[一-龥]/.test(originalLabel) ? 0 : 1;

  useEffect(() => {
    if (embedInMainHost) {
      patchClipHostTitleBarSession({ title: "" });
      return;
    }
    if (embedInPanelHost) {
      return;
    }
    if (isMainHostWindow()) {
      postMainHostChrome(`设置 — ${selectedConfigLabel}`);
      return;
    }
    if (isClipboardHostWindow()) {
      postClipboardHostChrome(`${location.pathname}${location.search || ""}`, false, true);
      return;
    }
    postSettingsHostChrome(`设置 — ${selectedConfigLabel}`);
  }, [embedInMainHost, embedInPanelHost, location.pathname, location.search, selectedConfigLabel]);

  const searchNeedle = searchQuery.trim().toLowerCase();

  const mainHostMenuTabItems = useMemo(
    () =>
      MAIN_HOST_MENU_CONFIG_IDS.filter((id) => configs.some((cfg) => cfg.id === id)).map((id) => ({
        id,
        label: formsByConfigId[id]?.configLabel ?? configs.find((cfg) => cfg.id === id)?.label ?? id,
        to: settingsConfigPath(id)
      })),
    [configs, formsByConfigId, settingsConfigPath]
  );
  const showMainHostMenuTabs =
    embedInMainHost
    && !searchNeedle
    && isMainHostMenuSettingsPath(location.pathname)
    && mainHostMenuTabItems.length > 1;

  const searchMatchesFlat = useMemo(() => {
    if (!searchNeedle) {
      return [];
    }

    const flat: FieldRowModel[] = [];
    for (const entry of Object.values(formsByConfigId)) {
      for (const field of entry.fields) {
        if (fieldMatchesQuery(searchNeedle, field, entry.configLabel)
          || matchesSettingsLayout(entry.configId, field.key, searchNeedle, /[一-龥]/.test(entry.configLabel) ? 0 : 1)) {
          flat.push({ configId: entry.configId, configLabel: entry.configLabel, field });
        }
      }
    }

    flat.sort((a, b) =>
      a.configLabel.localeCompare(b.configLabel, "zh-CN")
      || compareSettingsFields(a.field, b.field)
      || a.field.label.localeCompare(b.field.label, "zh-CN")
    );

    return flat;
  }, [searchNeedle, formsByConfigId]);

  useEffect(() => {
    setSearchScopeConfigId(null);
  }, [searchQuery]);

  const searchHitConfigIds = useMemo(() => {
    const s = new Set<string>();
    for (const row of searchMatchesFlat) {
      s.add(row.configId);
    }
    return s;
  }, [searchMatchesFlat]);

  const sidebarNavConfigs = useMemo(() => {
    if (!searchNeedle) {
      return configs;
    }
    return configs.filter((c) => searchHitConfigIds.has(c.id));
  }, [configs, searchNeedle, searchHitConfigIds]);

  const searchMatchesVisible = useMemo(() => {
    if (!searchNeedle) {
      return [];
    }
    if (!searchScopeConfigId) {
      return searchMatchesFlat;
    }
    return searchMatchesFlat.filter((r) => r.configId === searchScopeConfigId);
  }, [searchNeedle, searchScopeConfigId, searchMatchesFlat]);

  const scopedSearchLabel =
    searchScopeConfigId && formsByConfigId[searchScopeConfigId]
      ? formsByConfigId[searchScopeConfigId].configLabel
      : "";

  const groupedBrowseFields = useMemo(() => {
    const { groups, remaining } = settingsSections(activeConfigId, activeEntry?.fields ?? [], (field) => field.key, languageIndex);
    return [...groups, ...groupFieldsBySettingsGroup(remaining).map(([title, items]) => ({ title, items, hint: undefined }))];
  }, [activeConfigId, activeEntry, languageIndex]);

  const groupedPanelHostEmbedFields = useMemo(
    () => groupPanelHostEmbedFieldRows(collectPanelHostEmbedFieldRows(formsByConfigId)),
    [formsByConfigId]
  );

  const groupedSearchResults = useMemo(
    () => groupSearchResultsByConfig(searchMatchesVisible),
    [searchMatchesVisible]
  );

  const searchSpansMultipleConfigs = groupedSearchResults.length > 1;

  const isDirty = dirtyBump >= 0 && dirtyConfigIdsRef.current.size > 0;

  const canUndo =
    !loading
    && Object.keys(sessionUndoBaselineRef.current).length > 0
    && !formsCacheEqual(formsByConfigId, sessionUndoBaselineRef.current);

  const markDirty = useCallback((configId: string) => {
    editRevisionsRef.current[configId] = (editRevisionsRef.current[configId] ?? 0) + 1;
    dirtyConfigIdsRef.current.add(configId);
    setDirtyBump((n) => n + 1);
  }, []);

  const clearAllDirty = useCallback(() => {
    dirtyConfigIdsRef.current.clear();
    setDirtyBump((n) => n + 1);
  }, []);

  const loadFormEntry = useCallback((config: ConfigCatalogItemDto): Promise<FormsCacheEntry> => {
    const existing = formLoadPromisesRef.current.get(config.id);
    if (existing) {
      return existing;
    }

    let request: Promise<FormsCacheEntry>;
    request = withSettingsLoadTimeout(clipApi.getConfigForm(config.id))
      .then((payload) => {
        const configId = payload.configId || config.id;
        return {
          configId,
          configLabel: payload.configLabel || config.label,
          fields: normalizeFields(payload.fields ?? [])
        };
      })
      .finally(() => {
        if (formLoadPromisesRef.current.get(config.id) === request) {
          formLoadPromisesRef.current.delete(config.id);
        }
      });
    formLoadPromisesRef.current.set(config.id, request);
    return request;
  }, []);

  const mergeLoadedFormEntries = useCallback(
    (entries: readonly FormsCacheEntry[], replace: boolean): Record<string, FormsCacheEntry> => {
      const loaded: Record<string, FormsCacheEntry> = {};
      for (const entry of entries) {
        loaded[entry.configId] = entry;
      }

      const next = replace ? loaded : { ...formsByConfigIdRef.current, ...loaded };
      formsByConfigIdRef.current = next;
      setFormsByConfigId(next);

      const loadedSnapshot = cloneFormsByConfigId(loaded);
      persistedFormsSnapshotRef.current = replace
        ? cloneFormsByConfigId(next)
        : { ...persistedFormsSnapshotRef.current, ...loadedSnapshot };
      sessionUndoBaselineRef.current = replace
        ? cloneFormsByConfigId(next)
        : { ...sessionUndoBaselineRef.current, ...loadedSnapshot };
      return next;
    },
    []
  );

  const updateFieldValue = useCallback(
    (configId: string, fieldKey: string, value: boolean | number | string | null) => {
      setSaveNotice(null);
      const patched = patchFormFieldValue(formsByConfigIdRef.current, configId, fieldKey, value);
      if (!patched) {
        return;
      }
      formsByConfigIdRef.current = patched.next;
      setFormsByConfigId(patched.next);
      markDirty(configId);
      scheduleThrottledAutoSave();
    },
    [markDirty, scheduleThrottledAutoSave]
  );

  const requestFieldValueChange = useCallback(
    (configId: string, fieldKey: string, value: boolean | number | string | null) => {
      if (
        configId === "clip"
        && fieldKey === "MaxItemSize"
        && typeof value === "number"
        && Number.isFinite(value)
      ) {
        void (async () => {
          try {
            const cfg = await clipApi.getConfig();
            const nonPinned = typeof cfg.nonPinnedItemCount === "number" ? cfg.nonPinnedItemCount : 0;
            if (value < nonPinned) {
              setMaxItemSizeConfirm({ next: value, excess: nonPinned - value });
              return;
            }
          } catch {
            // If stats unavailable, still allow change (backend debounce + MessageBox remain).
          }
          updateFieldValue(configId, fieldKey, value);
        })();
        return;
      }

      updateFieldValue(configId, fieldKey, value);
    },
    [updateFieldValue]
  );

  const patchConfigFields = useCallback(
    (configId: string, patch: Record<string, boolean | number | string | null>) => {
      setSaveNotice(null);
      const patched = patchFormFieldValues(formsByConfigIdRef.current, configId, patch);
      if (!patched) {
        return;
      }
      formsByConfigIdRef.current = patched.next;
      setFormsByConfigId(patched.next);
      markDirty(configId);
      if (configId === PANEL_CONFIG_ID && Object.prototype.hasOwnProperty.call(patch, PANEL_STYLE_FIELD_KEY)) {
        flushSaveNowRef.current();
      } else {
        scheduleThrottledAutoSave();
      }
    },
    [markDirty, scheduleThrottledAutoSave]
  );

  const applySavedForm = useCallback((
    configId: string,
    submitted: FormsCacheEntry,
    submittedRevision: number,
    payload: ConfigFormResponse
  ): void => {
    const cid = payload.configId || configId;
    const current = formsByConfigIdRef.current[cid] ?? formsByConfigIdRef.current[configId] ?? submitted;
    const merged = mergeSettingsSaveResponse(
      submitted.fields, current.fields, normalizeFields(payload.fields ?? submitted.fields)
    );
    const entry = { configId: cid, configLabel: payload.configLabel || current.configLabel, fields: merged.fields };
    const latest = { ...formsByConfigIdRef.current, [cid]: entry };
    formsByConfigIdRef.current = latest;
    setFormsByConfigId(latest);
    persistedFormsSnapshotRef.current = {
      ...persistedFormsSnapshotRef.current,
      [cid]: { ...entry, fields: merged.persistedFields }
    };
    if ((editRevisionsRef.current[configId] ?? 0) === submittedRevision && !merged.hasNewerValues) {
      dirtyConfigIdsRef.current.delete(configId);
      dirtyConfigIdsRef.current.delete(cid);
    } else {
      dirtyConfigIdsRef.current.add(cid);
    }
  }, []);

  const saveAllDirty = useCallback(
    async (): Promise<void> => {
      const ids = Array.from(dirtyConfigIdsRef.current);
      if (ids.length === 0) {
        return;
      }
      if (loadingRef.current) {
        return;
      }
      if (savingRef.current) {
        if (dirtyConfigIdsRef.current.size > 0) {
          scheduleThrottledAutoSaveRef.current();
        }
        return;
      }

      let completed = false;
      try {
        setError("");
        setSaving(true);
        savingRef.current = true;
        const noticeMessages: ConfigFormMessageDto[] = [];

        for (const configId of ids) {
          const entry = formsByConfigIdRef.current[configId];
          if (!entry) {
            continue;
          }

          const values = buildConfigValues(entry.fields);
          const submittedRevision = editRevisionsRef.current[configId] ?? 0;
          const payload = await clipApi.updateConfigForm(configId, { values });
          applySavedForm(configId, entry, submittedRevision, payload);
          noticeMessages.push(...(payload.messages ?? []));
        }

        setConnected(true);
        setSavedAt(new Date().toLocaleTimeString());
        setSaveNotice(buildSettingsSaveNotice(noticeMessages));
        setDirtyBump((n) => n + 1);
        void syncUiThemeFromClipConfigAfterSettingsSave();
        if (ids.some((id) => id === "global")) {
          void refreshHostElevation();
        }
        if (ids.some((id) => id === PANEL_CONFIG_ID)) {
          dispatchPanelContentRefresh();
        }
        if (ids.some((id) => id === "clip")) {
          dispatchClipFilterTabsChanged();
        }
        completed = true;
      } catch (err) {
        setError((err as Error).message || "保存配置失败");
        setSaveNotice(null);
        setConnected(false);
      } finally {
        savingRef.current = false;
        setSaving(false);
        if (completed && dirtyConfigIdsRef.current.size > 0) {
          scheduleThrottledAutoSaveRef.current();
        }
      }
    },
    [applySavedForm, refreshHostElevation]
  );

  useEffect(() => {
    saveAllDirtyRef.current = saveAllDirty;
  }, [saveAllDirty]);

  useEffect(() => {
    const onTabsChanged = (): void => {
      if (!formsByConfigIdRef.current.clip) {
        return;
      }
      void clipApi
        .getConfigForm("clip")
        .then((payload) => {
          const field = (payload.fields ?? []).find((item) => item.key === CLIP_FILTER_ITEMS_FORM_KEY);
          if (!field) {
            return;
          }
          const nextValue =
            typeof field.value === "string" ? field.value : String(field.value ?? "");
          const live = patchFormFieldValue(
            formsByConfigIdRef.current,
            "clip",
            CLIP_FILTER_ITEMS_FORM_KEY,
            nextValue
          );
          if (!live) {
            return;
          }
          formsByConfigIdRef.current = live.next;
          setFormsByConfigId(live.next);
          const persisted = patchFormFieldValue(
            persistedFormsSnapshotRef.current,
            "clip",
            CLIP_FILTER_ITEMS_FORM_KEY,
            nextValue
          );
          if (persisted) {
            persistedFormsSnapshotRef.current = persisted.next;
          }
        })
        .catch(() => undefined);
    };
    window.addEventListener(CEA_CLIP_FILTER_TABS_CHANGED, onTabsChanged);
    return () => window.removeEventListener(CEA_CLIP_FILTER_TABS_CHANGED, onTabsChanged);
  }, []);

  const undoToSessionBaseline = useCallback((): void => {
    cancelPendingAutoSaveTimer();
    const baseline = sessionUndoBaselineRef.current;
    if (Object.keys(baseline).length === 0) {
      return;
    }
    const restored = cloneFormsByConfigId(baseline);
    setFormsByConfigId(restored);
    formsByConfigIdRef.current = restored;

    const persisted = persistedFormsSnapshotRef.current;
    dirtyConfigIdsRef.current.clear();
    for (const configId of Object.keys(restored)) {
      const r = restored[configId];
      const p = persisted[configId];
      if (!p) {
        dirtyConfigIdsRef.current.add(configId);
        continue;
      }
      const rv = buildConfigValues(r.fields);
      const pv = buildConfigValues(p.fields);
      const keys = new Set([...Object.keys(rv), ...Object.keys(pv)]);
      let differs = false;
      for (const k of keys) {
        if (rv[k] !== pv[k]) {
          differs = true;
          break;
        }
      }
      if (differs) {
        dirtyConfigIdsRef.current.add(configId);
      }
    }
    setDirtyBump((n) => n + 1);
    setError("");
    scheduleThrottledAutoSave();
  }, [cancelPendingAutoSaveTimer, scheduleThrottledAutoSave]);

  const hydrateCatalogAndForms = useCallback(
    async (requestedConfigId?: string): Promise<void> => {
      const generation = ++hydrationGenerationRef.current;
      setError("");
      setSaveNotice(null);
      setLoading(true);
      try {
        const catalog = await withSettingsLoadTimeout(clipApi.getConfigCatalog());
        const options = sortSettingsCatalog(catalog.configs ?? []);
        if (generation !== hydrationGenerationRef.current) {
          return;
        }

        if (!options.length) {
          setConfigs([]);
          setFormsByConfigId({});
          formsByConfigIdRef.current = {};
          persistedFormsSnapshotRef.current = {};
          sessionUndoBaselineRef.current = {};
          lastThrottledAutoSaveAtRef.current = 0;
          setConnected(true);
          clearAllDirty();
          return;
        }

        const formOptions = options.filter((c) => !FORMLESS_SETTINGS_CONFIG_IDS.has(c.id));
        const preferredOption =
          formOptions.find((option) => option.id === requestedConfigId)
          ?? formOptions.find((option) => option.id === routeConfigId)
          ?? formOptions[0];
        // Main/settings should become interactive after its current category arrives. The
        // remaining forms are fetched only when the user opens them or starts a global search.
        // Panel-host settings still need their combined form model and therefore load all.
        const initialOptions = FORMLESS_SETTINGS_CONFIG_IDS.has(requestedConfigId ?? routeConfigId ?? "") ? [] : embedInPanelHost
          ? formOptions
          : preferredOption
            ? [preferredOption]
            : [];
        const settled = await Promise.allSettled(
          initialOptions.map(loadFormEntry)
        );
        if (generation !== hydrationGenerationRef.current) {
          return;
        }

        const loadedEntries: FormsCacheEntry[] = [];
        const failedIds: string[] = [];

        for (let i = 0; i < settled.length; i++) {
          const result = settled[i];
          const opt = initialOptions[i];
          if (result.status === "fulfilled") {
            loadedEntries.push(result.value);
          } else {
            failedIds.push(opt.id);
          }
        }

        setConfigs(options);
        const nextCache = mergeLoadedFormEntries(loadedEntries, true);
        lastThrottledAutoSaveAtRef.current = 0;

        if (!embedInPanelHost) {
          const fallbackId = options.some((x) => x.id === requestedConfigId) ? (requestedConfigId as string) : options[0].id;

          const routeOk = Boolean(routeConfigId && options.some((x) => x.id === routeConfigId));
          if (fallbackId && (!routeOk || routeConfigId !== fallbackId)) {
            void navigate(settingsConfigPath(fallbackId), { replace: true });
          }
        } else if (embedInPanelHost && routeConfigId) {
          void navigate(routeBase, { replace: true });
        }

        if (failedIds.length) {
          setError(`部分配置未能加载: ${failedIds.join(", ")}`);
        } else {
          setError("");
        }

        setConnected(initialOptions.length === 0 || Object.keys(nextCache).length > 0);
        clearAllDirty();
      } catch (err) {
        if (generation !== hydrationGenerationRef.current) {
          return;
        }
        setError((err as Error)?.message || "加载设置失败");
        setConnected(false);
      } finally {
        if (generation === hydrationGenerationRef.current) {
          setLoading(false);
        }
      }
    },
    [
      clearAllDirty,
      embedInPanelHost,
      loadFormEntry,
      mergeLoadedFormEntries,
      navigate,
      routeBase,
      routeConfigId,
      settingsConfigPath
    ]
  );

  useEffect(() => {
    const onWebViewResume = (): void => {
      void refreshHostElevation();
      if (!loadingRef.current && dirtyConfigIdsRef.current.size === 0) {
        void hydrateCatalogAndForms(activeConfigIdRef.current || routeConfigId);
      }
    };
    window.addEventListener("clip-host-webview-resume", onWebViewResume);
    return () => {
      window.removeEventListener("clip-host-webview-resume", onWebViewResume);
    };
  }, [refreshHostElevation, hydrateCatalogAndForms, routeConfigId]);

  useEffect(() => {
    const switchedConfig = lastRouteConfigIdRef.current !== routeConfigId;
    lastRouteConfigIdRef.current = routeConfigId;
    const routeLoadGeneration = ++routeLoadGenerationRef.current;

    void (async () => {
      if (configs.length === 0) {
        await hydrateCatalogAndForms(routeConfigId);
        return;
      }

      if (!switchedConfig) {
        return;
      }

      cancelPendingAutoSaveTimer();
      await saveAllDirtyRef.current();

      const option = configs.find((config) => config.id === routeConfigId);
      if (!option || FORMLESS_SETTINGS_CONFIG_IDS.has(option.id)) {
        return;
      }

      if (formsByConfigIdRef.current[option.id]) {
        sessionUndoBaselineRef.current = cloneFormsByConfigId(formsByConfigIdRef.current);
        lastThrottledAutoSaveAtRef.current = 0;
        setError("");
        return;
      }

      setLoading(true);
      try {
        const entry = await loadFormEntry(option);
        if (routeLoadGeneration !== routeLoadGenerationRef.current) {
          return;
        }
        const next = mergeLoadedFormEntries([entry], false);
        sessionUndoBaselineRef.current = cloneFormsByConfigId(next);
        lastThrottledAutoSaveAtRef.current = 0;
        setConnected(true);
        setError("");
      } catch (err) {
        if (routeLoadGeneration !== routeLoadGenerationRef.current) {
          return;
        }
        setError((err as Error)?.message || "加载设置失败");
        setConnected(false);
      } finally {
        if (routeLoadGeneration === routeLoadGenerationRef.current) {
          setLoading(false);
        }
      }
    })();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [routeConfigId]);

  useEffect(() => {
    if (!searchNeedle || configs.length === 0) {
      return;
    }

    const missingOptions = configs.filter(
      (config) =>
        !FORMLESS_SETTINGS_CONFIG_IDS.has(config.id)
        && !formsByConfigIdRef.current[config.id]
    );
    if (missingOptions.length === 0) {
      return;
    }

    let disposed = false;
    setLoading(true);
    void Promise.allSettled(missingOptions.map(loadFormEntry)).then((settled) => {
      if (disposed) {
        return;
      }

      const loadedEntries: FormsCacheEntry[] = [];
      const failedIds: string[] = [];
      for (let i = 0; i < settled.length; i++) {
        const result = settled[i];
        if (result.status === "fulfilled") {
          loadedEntries.push(result.value);
        } else {
          failedIds.push(missingOptions[i].id);
        }
      }

      if (loadedEntries.length > 0) {
        mergeLoadedFormEntries(loadedEntries, false);
        setConnected(true);
      }
      setError(failedIds.length > 0 ? `部分配置未能加载: ${failedIds.join(", ")}` : "");
      setLoading(false);
    });

    return () => {
      disposed = true;
      setLoading(false);
    };
  }, [configs, loadFormEntry, mergeLoadedFormEntries, searchNeedle]);

  useEffect(() => {
    if (embedInPanelHost || !configs.length || !activeConfigId) {
      return;
    }

    const exists = configs.some((cfg) => cfg.id === activeConfigId);
    if (!exists) {
      const fallback = configs[0].id;
      void navigate(settingsConfigPath(fallback), { replace: true });
    }
  }, [configs, activeConfigId, embedInPanelHost, navigate, settingsConfigPath]);

  const pickFolderForField = useCallback(
    async (configId: string, fieldKey: string, currentPath: string): Promise<void> => {
      try {
        setError("");
        const composite = folderPickComposite(configId, fieldKey);
        folderPickingCompositeRef.current = composite;
        setFolderPickingComposite(composite);
        const trimmed = currentPath.trim();
        const res = await clipApi.pickFolder(trimmed ? { initialPath: trimmed } : {});
        if (!res.cancelled && res.path) {
          updateFieldValue(configId, fieldKey, res.path);
        }
        setConnected(true);
      } catch (err) {
        setError((err as Error).message || "选择文件夹失败");
        setSaveNotice(null);
        setConnected(false);
      } finally {
        folderPickingCompositeRef.current = null;
        setFolderPickingComposite(null);
      }
    },
    [updateFieldValue]
  );

  const pickImageFileForField = useCallback(
    async (configId: string, fieldKey: string, currentPath: string): Promise<void> => {
      try {
        setError("");
        const composite = imageFilePickComposite(configId, fieldKey);
        imageFilePickingCompositeRef.current = composite;
        setImageFilePickingComposite(composite);

        let pickedPath = "";
        if (isClipHostWebView()) {
          const trimmed = currentPath.trim();
          const res = await clipApi.pickImageFile(trimmed ? { initialPath: trimmed } : {});
          if (res.cancelled) {
            return;
          }
          pickedPath = readNativePickPath(res);
        } else {
          const file = await pickImageFileViaBrowserInput();
          if (!file) {
            return;
          }
          const res = await clipApi.stageWindowBackgroundImage(file);
          if (res.cancelled) {
            return;
          }
          pickedPath = readNativePickPath(res);
        }

        if (!pickedPath) {
          return;
        }

        cancelPendingAutoSaveTimer();
        const patched = patchFormFieldValue(formsByConfigIdRef.current, configId, fieldKey, pickedPath);
        if (!patched) {
          return;
        }

        formsByConfigIdRef.current = patched.next;
        setFormsByConfigId(patched.next);
        markDirty(configId);

        setSaving(true);
        const entry = patched.next[configId];
        const submittedRevision = editRevisionsRef.current[configId] ?? 0;
        const payload = await clipApi.updateConfigForm(configId, {
          values: buildConfigValues(patched.fields)
        });
        applySavedForm(configId, entry, submittedRevision, payload);
        setDirtyBump((n) => n + 1);
        setSavedAt(new Date().toLocaleTimeString());
        setSaveNotice(buildSettingsSaveNotice(payload.messages ?? []));

        syncWindowBackgroundImageFromPath(pickedPath);
        dispatchWindowBackgroundImageChange(pickedPath);
        void syncUiThemeFromClipConfigAfterSettingsSave();
        setConnected(true);
      } catch (err) {
        setError((err as Error).message || "选择图片失败");
        setSaveNotice(null);
        setConnected(false);
      } finally {
        setSaving(false);
        imageFilePickingCompositeRef.current = null;
        setImageFilePickingComposite(null);
        if (dirtyConfigIdsRef.current.size > 0) {
          scheduleThrottledAutoSaveRef.current();
        }
      }
    },
    [applySavedForm, cancelPendingAutoSaveTimer, markDirty]
  );

  useEffect(() => {
    const handleWindowBlur = (): void => {
      if (dirtyConfigIdsRef.current.size === 0) {
        return;
      }
      flushSaveNow();
    };
    const handlePageHide = (): void => {
      if (dirtyConfigIdsRef.current.size === 0) {
        return;
      }
      flushSaveNow();
    };
    const handleVisibilityChange = (): void => {
      if (document.visibilityState === "hidden" && dirtyConfigIdsRef.current.size > 0) {
        flushSaveNow();
      }
    };
    const handleDocumentFocusOut = (event: FocusEvent): void => {
      const next = event.relatedTarget as Node | null;
      if (!next && dirtyConfigIdsRef.current.size > 0) {
        flushSaveNow();
      }
    };

    window.addEventListener("blur", handleWindowBlur);
    window.addEventListener("pagehide", handlePageHide);
    document.addEventListener("visibilitychange", handleVisibilityChange);
    document.addEventListener("focusout", handleDocumentFocusOut, true);
    return () => {
      window.removeEventListener("blur", handleWindowBlur);
      window.removeEventListener("pagehide", handlePageHide);
      document.removeEventListener("visibilitychange", handleVisibilityChange);
      document.removeEventListener("focusout", handleDocumentFocusOut, true);
    };
  }, [flushSaveNow]);

  useEffect(() => () => cancelPendingAutoSaveTimer(), [cancelPendingAutoSaveTimer]);

  const renderFieldRow = (model: FieldRowModel): JSX.Element | null => {
    const useClipPlacementComposite = !searchNeedle && isClipTriggerSettingsConfig(model.configId);
    const usePanelPlacementComposite = !searchNeedle && model.configId === "panel";

    if (useClipPlacementComposite && isClipWindowPlacementCompositeField(model.configId, model.field.key)) {
      return !embedInPanelHost && model.field.key === "ShowWindowLocation" ? <ClipWindowPlacementSettings
        key={model.field.key} fields={formsByConfigId[model.configId]?.fields ?? []}
        onChange={(key, value) => updateFieldValue(model.configId, key, value)} /> : null;
    }

    if (usePanelPlacementComposite && isPanelWindowPlacementCompositeField(model.configId, model.field.key)) {
      return !embedInPanelHost && model.field.key === "ShowWindowLocation1" ? <PanelWindowPlacementSettings
        key={model.field.key} fields={formsByConfigId[model.configId]?.fields ?? []}
        onChange={(key, value) => updateFieldValue(model.configId, key, value)} /> : null;
    }

    if (!isQuickPasteSelectionMemorySecondsVisible(model.configId, model.field.key, formsByConfigId)) {
      return null;
    }

    const rowId = `setting-${model.configId}-${model.field.key}`;
    const showRunAsAdminBadge =
      model.configId === GLOBAL_SETTINGS_CONFIG_ID && model.field.key === RUN_AS_ADMINISTRATOR_FIELD_KEY;
    const editor = (
      <SettingFieldEditor
        configId={model.configId}
        field={model.field}
        connected={connected}
        folderPickingComposite={folderPickingComposite}
        imageFilePickingComposite={imageFilePickingComposite}
        onChange={(v) => requestFieldValueChange(model.configId, model.field.key, v)}
        patchFields={(patch) => patchConfigFields(model.configId, patch)}
        onPickFolder={(path) => void pickFolderForField(model.configId, model.field.key, path)}
        onPickImageFile={(path) => void pickImageFileForField(model.configId, model.field.key, path)}
      />
    );
    const row = (
      <SettingsItemRow
        key={`${model.configId}-${model.field.key}`}
        rowId={rowId}
        field={embedInPanelHost || model.field.key === "PlainTextPasteByDefault" ? model.field : {
          ...model.field, label: settingsFieldLabel(model.field.key, model.field.label, /[一-龥]/.test(model.configLabel) ? 0 : 1)
        }}
        titleAccessory={
          showRunAsAdminBadge ? (
            <HostElevationBadge status={hostElevationStatus} standardDetailTitle={hostElevationStandardTitle} />
          ) : undefined
        }
      >
        {editor}
      </SettingsItemRow>
    );

    if (embedInPanelHost && useClipPlacementComposite && shouldRenderClipWindowPlacementBlock(model.configId, model.field.key)) {
      const entry = formsByConfigId[model.configId];
      return (
        <>
          <ClipWindowPlacementSettings
            key={`${model.configId}-window-placement`}
            fields={entry?.fields ?? []}
            onChange={(key, value) => updateFieldValue(model.configId, key, value)}
          />
          {row}
        </>
      );
    }

    if (embedInPanelHost && usePanelPlacementComposite && shouldRenderPanelWindowPlacementBlock(model.configId, model.field.key)) {
      const entry = formsByConfigId[model.configId];
      return (
        <>
          <PanelWindowPlacementSettings
            key={`${model.configId}-window-placement`}
            fields={entry?.fields ?? []}
            onChange={(key, value) => updateFieldValue(model.configId, key, value)}
          />
          {row}
        </>
      );
    }

    return row;
  };

  const onSearchNavClick = useCallback(
    (configId: string): void => {
      if (searchNeedle) {
        setSearchScopeConfigId(configId);
      }
    },
    [searchNeedle]
  );

  const navPickerValue =
    searchNeedle && !searchScopeConfigId ? "" : (searchScopeConfigId ?? activeConfigId);

  const navPickerOptions = useMemo(() => {
    const items = sidebarNavConfigs.map((cfg) => ({
      key: cfg.id,
      name: browseLabel(cfg.id, cfg.label),
      des: ""
    }));
    if (searchNeedle && !searchScopeConfigId) {
      return [{ key: "", name: "选择分类", des: "" }, ...items];
    }
    return items;
  }, [sidebarNavConfigs, searchNeedle, searchScopeConfigId]);

  const onNavPickerChange = useCallback(
    (configId: string): void => {
      if (!configId) {
        return;
      }
      navigate(settingsConfigPath(configId));
      onSearchNavClick(configId);
    },
    [navigate, onSearchNavClick, settingsConfigPath]
  );

  return (
    <div
      className={[
        "app settings-page",
        searchNeedle ? "settings-page--searching" : "",
        embedInPanelHost ? "settings-page--panel-embed" : "",
        embedInMainHost ? "settings-page--main-embed" : ""
      ]
        .filter(Boolean)
        .join(" ")}
    >
      {embedInHostShell ? null : (
      <aside className="settings-sidebar">
        <div className="settings-sidebar-title">配置分类</div>
        <div className="settings-sidebar-filter">
          <div className="settings-sidebar-filter-row">
            <FilterBox
              value={searchQuery}
              onValueChange={setSearchQuery}
              placeholder="搜索设置…"
              title="搜索全部配置分类；双击输入框清空"
              className="settings-filterbox-input"
              clearOnDoubleClick
            />
            <div className="settings-sidebar-nav-picker">
              <SettingsEnumPicker
                value={navPickerValue}
                options={navPickerOptions}
                onChange={onNavPickerChange}
                ariaLabel="配置分类"
                stretchClass=""
                disabled={sidebarNavConfigs.length === 0}
              />
            </div>
          </div>
          {searchNeedle ? (
            <p id="settings-search-mode-hint" className="settings-sidebar-search-hint">
              {searchScopeConfigId
                ? "当前搜索 + 已选分类。修改搜索词将取消分类筛选。"
                : "以下为全部匹配项。点选分类可只看该分类；左侧仅显示有结果的分类。"}
            </p>
          ) : null}
        </div>
        <nav
          className={[
            "settings-sidebar-nav",
            searchNeedle && !searchScopeConfigId ? "settings-sidebar-nav--awaiting-scope" : ""
          ]
            .filter(Boolean)
            .join(" ")}
          aria-label="配置导航"
          aria-describedby={searchNeedle ? "settings-search-mode-hint" : undefined}
        >
          {sidebarNavConfigs.length === 0 && searchNeedle ? (
            <p className="settings-sidebar-empty">没有分类包含当前关键词</p>
          ) : (
            sidebarNavConfigs.map((cfg) => (
              <NavLink
                key={cfg.id}
                to={settingsConfigPath(cfg.id)}
                className={({ isActive }) => {
                  const selected = searchNeedle ? searchScopeConfigId === cfg.id : isActive;
                  return ["settings-nav-link", selected ? "is-active" : ""].filter(Boolean).join(" ");
                }}
                onClick={() => onSearchNavClick(cfg.id)}
              >
                {browseLabel(cfg.id, cfg.label)}
              </NavLink>
            ))
          )}
        </nav>
      </aside>
      )}

      <section className="settings-section">
        {embedInHostShell ? null : (
        <header className="settings-main-toolbar">
          <div className="settings-toolbar-head">
            <h2 className="settings-toolbar-title">
              {searchNeedle
                ? searchScopeConfigId && scopedSearchLabel
                  ? `搜索结果 — ${scopedSearchLabel}`
                  : "搜索结果"
                : `设置 — ${selectedConfigLabel}`}
            </h2>
          </div>
        </header>
        )}

        <div className="settings-scroll">
          {embedInMainHost && !searchNeedle ? (
            <header className="settings-page-heading">
              <h2>{selectedConfigLabel}</h2>
            </header>
          ) : null}
          {loading ? (
            <p className="settings-loading" role="status" aria-live="polite">
              正在加载设置…
            </p>
          ) : null}
          {!loading && error && configs.length === 0 ? (
            <div className="settings-load-error" role="alert">
              <p className="settings-placeholder">设置加载失败：{error}</p>
              <button
                type="button"
                className="clip-clear-dialog-btn"
                onClick={() => void hydrateCatalogAndForms(routeConfigId)}
              >
                重试
              </button>
            </div>
          ) : null}
          {embedInMainHost && !searchNeedle && showMainHostMenuTabs ? (
            <header className="settings-main-host-page-header">
              <nav className="main-host-menu-settings-tabs" aria-label="菜单分类">
                {mainHostMenuTabItems.map((tab) => (
                  <NavLink
                    key={tab.id}
                    to={tab.to}
                    className={({ isActive }) =>
                      ["main-host-menu-settings-tab", isActive ? "is-active" : ""].filter(Boolean).join(" ")
                    }
                  >
                    {tab.label}
                  </NavLink>
                ))}
              </nav>
            </header>
          ) : null}
          {searchNeedle ? (
            searchMatchesFlat.length === 0 ? (
              <p className="settings-placeholder">没有与「{searchQuery.trim()}」匹配的设置项。</p>
            ) : searchMatchesVisible.length === 0 ? (
              <p className="settings-placeholder">当前分类下没有与「{searchQuery.trim()}」匹配的设置项。</p>
            ) : (
              <div className="settings-flow">
                {groupedSearchResults.map(({ configId, configLabel, groups }) => (
                  <section key={configId} className="settings-search-config-block">
                    {searchSpansMultipleConfigs ? (
                      <h3 className="settings-config-block-heading">{configLabel}</h3>
                    ) : null}
                    <SettingsFieldGroupList
                      groups={groups}
                      groupKeyPrefix={`${configId}-`}
                      sortFields={(a, b) => a.field.order - b.field.order}
                      renderField={(row) => renderFieldRow(row) ?? <></>}
                    />
                  </section>
                ))}
              </div>
            )
          ) : embedInPanelHost ? (
            <div className="settings-flow">
              <SettingsFieldGroupList
                groups={groupedPanelHostEmbedFields}
                sortFields={(a, b) => a.field.order - b.field.order}
                renderField={(row) => renderFieldRow(row) ?? <></>}
              />
            </div>
          ) : (
            <div className="settings-flow">
              {activeConfigId === USER_SETTINGS_CONFIG_ID ? <SettingsUserIntro /> : null}
              {MOBILE_SYNC_UI_VISIBLE && activeConfigId === "mobileSync" ? <MobileSyncSettings /> : null}
              {activeConfigId !== "mobileSync" && !loading && !(error && configs.length === 0) && (activeEntry?.fields?.length ?? 0) === 0 ? (
                <p className="settings-placeholder">
                  {error ? "设置项未能加载。" : "当前分类没有可显示的设置项。"}
                </p>
              ) : null}
              {groupedBrowseFields.map(({ title, hint, items }) => {
                const rows = items.map((field) => renderFieldRow({
                  configId: activeConfigId, configLabel: selectedConfigLabel, field
                }));
                if (!rows.some(Boolean)) return null;
                const key = activeConfigId + "-" + items[0].key;
                if (hint) return <details className="settings-browse-group settings-details" key={key}
                  onToggle={(event) => {
                    if (event.currentTarget.open) event.currentTarget.scrollIntoView({ block: "nearest" });
                  }}>
                  <summary>{title}<small>{hint}</small></summary>
                  <div className="settings-flow-list">{rows}</div>
                </details>;
                return <section key={key} className="settings-browse-group">
                  <h3 className="settings-group-heading">{title}</h3>
                  <div className="settings-flow-list">{rows}</div>
                </section>;
              })}
              {activeConfigId === "quickPaste" && activeEntry && <details className="settings-browse-group settings-details">
                <summary>{languageIndex ? "Quick actions" : "快捷操作"}</summary>
                <SettingsQuickPasteShortcutsNote />
              </details>}
            </div>
          )}
        </div>

        <div className="settings-actions">
          <span className="settings-save-summary">自动保存</span>
          <SettingsFieldHelpHint label="自动保存" description="修改后立即尝试保存，连续修改时每秒最多保存一次。切换分类、离开窗口或隐藏页面时立即保存。撤销恢复本次进入分类时的配置，包含已自动保存的修改；切换分类后更新基准。" />
          <button
            type="button"
            title="恢复为进入当前分类时的配置（含已自动保存的修改）；切换分类或重新加载后会更新基准"
            disabled={loading || saving || !canUndo}
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => undoToSessionBaseline()}
          >
            撤销修改
          </button>
          {!connected && <span className="settings-state warn">未连接后端</span>}
          {saving ? <span className="settings-state">正在保存…</span> : null}
          {!saving && !!savedAt ? <span className="settings-state">已保存: {savedAt}</span> : null}
          {!saving && saveNotice ? <span className={`settings-state ${saveNotice.tone}`}>{saveNotice.text}</span> : null}
          {isDirty && !saving ? <span className="settings-state">有未自动保存的更改</span> : null}
          {!!error && <div className="settings-error">错误: {error}</div>}
        </div>
      </section>

      {maxItemSizeConfirm ? (
        <div
          className="clip-clear-dialog-overlay"
          role="presentation"
          onClick={() => setMaxItemSizeConfirm(null)}
        >
          <div
            className="clip-clear-dialog"
            role="dialog"
            aria-modal="true"
            aria-labelledby="max-item-size-confirm-title"
            onClick={(event) => event.stopPropagation()}
          >
            <div id="max-item-size-confirm-title" className="clip-clear-dialog-title">
              确认降低历史条目上限
            </div>
            <p className="clip-clear-dialog-desc">
              当前有超过 {maxItemSizeConfirm.next} 条非置顶历史。确认后列表上限将改为{" "}
              {maxItemSizeConfirm.next}；大约每 10 秒会永久删除较早的约 {maxItemSizeConfirm.excess}{" "}
              条非置顶记录（置顶项不受影响），且无法恢复。
            </p>
            <div className="clip-clear-dialog-actions">
              <button
                type="button"
                className="clip-clear-dialog-btn"
                onClick={() => setMaxItemSizeConfirm(null)}
              >
                取消
              </button>
              <button
                type="button"
                className="clip-clear-dialog-btn warn"
                onClick={() => {
                  const next = maxItemSizeConfirm.next;
                  setMaxItemSizeConfirm(null);
                  updateFieldValue("clip", "MaxItemSize", next);
                }}
              >
                确认修改
              </button>
            </div>
          </div>
        </div>
      ) : null}
    </div>
  );
}
