import { useCallback, useEffect, useRef, useState } from "react";

import { clipApi, type ConfigFormFieldDto } from "../core/apiClient";
import { mergeSettingsSaveResponse } from "../core/settingsSaveResponse";
import {
  buildConfigValues,
  buildSettingsSaveNotice,
  HostElevationBadge,
  normalizeFields,
  patchFormFieldValue,
  RUN_AS_ADMINISTRATOR_FIELD_KEY,
  SettingFieldEditor,
  SettingsItemRow
} from "./SettingsPage";
import { groupFieldsBySettingsGroup, SettingsFieldGroupList } from "./settingsFieldGroups";

/** Virtual config: GlobalConfig system only on main home (SettingsFormFacade MainHomeGlobalConfigId). */
export const MAIN_HOME_GLOBAL_CONFIG_ID = "homeGlobal";

const AUTO_SAVE_THROTTLE_MS = 1000;

type HostElevationStatus = "loading" | "elevated" | "standard" | "unknown";

export function MainHostHomeGlobalSettings(): JSX.Element {
  const configId = MAIN_HOME_GLOBAL_CONFIG_ID;
  const [fields, setFields] = useState<ConfigFormFieldDto[]>([]);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [connected, setConnected] = useState(true);
  const [error, setError] = useState("");
  const [saveNotice, setSaveNotice] = useState<{ tone: "ok" | "warn"; text: string } | null>(null);
  const [hostElevationStatus, setHostElevationStatus] = useState<HostElevationStatus>("loading");
  const [hostElevationStandardTitle, setHostElevationStandardTitle] = useState<string | undefined>(undefined);

  const fieldsRef = useRef(fields);
  const dirtyRef = useRef(false);
  const editRevisionRef = useRef(0);
  const savingRef = useRef(false);
  const loadingRef = useRef(false);
  const autoSaveTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const lastAutoSaveAtRef = useRef(0);
  const scheduleAutoSaveRef = useRef<() => void>(() => {});

  useEffect(() => {
    fieldsRef.current = fields;
  }, [fields]);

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

  const saveDirty = useCallback(async (): Promise<void> => {
    if (!dirtyRef.current || loadingRef.current || savingRef.current) {
      return;
    }

    let completed = false;
    try {
      setSaving(true);
      savingRef.current = true;
      setError("");
      const submitted = fieldsRef.current;
      const submittedRevision = editRevisionRef.current;
      const payload = await clipApi.updateConfigForm(configId, {
        values: buildConfigValues(submitted)
      });
      const merged = mergeSettingsSaveResponse(submitted, fieldsRef.current, normalizeFields(payload.fields ?? submitted));
      setFields(merged.fields);
      fieldsRef.current = merged.fields;
      dirtyRef.current = submittedRevision !== editRevisionRef.current || merged.hasNewerValues;
      setConnected(true);
      setSaveNotice(buildSettingsSaveNotice(payload.messages ?? []));
      void refreshHostElevation();
      completed = true;
    } catch (err) {
      setError((err as Error).message || "保存失败");
      setSaveNotice(null);
      setConnected(false);
    } finally {
      setSaving(false);
      savingRef.current = false;
      if (completed && dirtyRef.current) {
        scheduleAutoSaveRef.current();
      }
    }
  }, [configId, refreshHostElevation]);

  const scheduleAutoSave = useCallback((): void => {
    if (autoSaveTimerRef.current != null) {
      clearTimeout(autoSaveTimerRef.current);
    }

    const now = Date.now();
    const elapsed = now - lastAutoSaveAtRef.current;
    const delay = elapsed >= AUTO_SAVE_THROTTLE_MS ? 0 : AUTO_SAVE_THROTTLE_MS - elapsed;

    autoSaveTimerRef.current = setTimeout(() => {
      autoSaveTimerRef.current = null;
      lastAutoSaveAtRef.current = Date.now();
      void saveDirty();
    }, delay);
  }, [saveDirty]);

  useEffect(() => {
    scheduleAutoSaveRef.current = scheduleAutoSave;
  }, [scheduleAutoSave]);

  const updateFieldValue = useCallback(
    (fieldKey: string, value: boolean | number | string | null): void => {
      const patched = patchFormFieldValue(
        { [configId]: { configId, configLabel: "", fields: fieldsRef.current } },
        configId,
        fieldKey,
        value
      );
      if (!patched) {
        return;
      }
      setSaveNotice(null);
      setFields(patched.fields);
      fieldsRef.current = patched.fields;
      editRevisionRef.current++;
      dirtyRef.current = true;
      scheduleAutoSave();
    },
    [configId, scheduleAutoSave]
  );

  const hydrate = useCallback(async (): Promise<void> => {
    loadingRef.current = true;
    setLoading(true);
    setError("");
    try {
      const payload = await clipApi.getConfigForm(configId);
      const nextFields = normalizeFields(payload.fields ?? []);
      setFields(nextFields);
      fieldsRef.current = nextFields;
      dirtyRef.current = false;
      setConnected(true);
    } catch (err) {
      setError((err as Error).message || "无法加载设置");
      setConnected(false);
    } finally {
      loadingRef.current = false;
      setLoading(false);
    }
  }, [configId]);

  useEffect(() => {
    void hydrate();
    void refreshHostElevation();
    return () => {
      if (autoSaveTimerRef.current != null) {
        clearTimeout(autoSaveTimerRef.current);
      }
    };
  }, [hydrate, refreshHostElevation]);

  useEffect(() => {
    const flush = (): void => {
      if (dirtyRef.current) {
        void saveDirty();
      }
    };
    window.addEventListener("pagehide", flush);
    document.addEventListener("visibilitychange", () => {
      if (document.visibilityState === "hidden") {
        flush();
      }
    });
    return () => {
      window.removeEventListener("pagehide", flush);
    };
  }, [saveDirty]);

  const groupedFields = groupFieldsBySettingsGroup(fields);

  return (
    <section className="main-home-section main-home-settings-embed" aria-label="系统">
      {error ? <p className="main-home-settings-embed-alert is-error">{error}</p> : null}
      {saveNotice ? (
        <p className={`main-home-settings-embed-alert is-${saveNotice.tone}`}>{saveNotice.text}</p>
      ) : null}

      {loading ? (
        <p className="main-home-settings-embed-loading">正在加载…</p>
      ) : (
        <div className="main-home-settings-embed-flow">
          <SettingsFieldGroupList
            groups={groupedFields}
            groupKeyPrefix="home-"
            sortFields={(a, b) => a.order - b.order}
            renderField={(field) => (
              <SettingsItemRow
                key={field.key}
                rowId={`setting-${configId}-${field.key}`}
                field={field}
                titleAccessory={
                  field.key === RUN_AS_ADMINISTRATOR_FIELD_KEY ? (
                    <HostElevationBadge
                      status={hostElevationStatus}
                      standardDetailTitle={hostElevationStandardTitle}
                    />
                  ) : undefined
                }
              >
                <SettingFieldEditor
                  configId={configId}
                  field={field}
                  connected={connected}
                  folderPickingComposite={null}
                  imageFilePickingComposite={null}
                  onChange={(value) => updateFieldValue(field.key, value)}
                  patchFields={(patch) => {
                    for (const [key, value] of Object.entries(patch)) {
                      updateFieldValue(key, value);
                    }
                  }}
                  onPickFolder={() => {}}
                  onPickImageFile={() => {}}
                />
              </SettingsItemRow>
            )}
          />
        </div>
      )}

      {saving ? <p className="main-home-settings-embed-state">正在保存…</p> : null}
    </section>
  );
}
