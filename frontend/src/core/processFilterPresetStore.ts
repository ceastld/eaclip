import { callHost } from "../bridge/hostClient";
import { HostBridgeMethods } from "../bridge/methods";
import { isTauriClipHost } from "./clipHostEnvironment";

export const PROCESS_FILTER_PRESETS_STORAGE_KEY = "intellitools.clip.customProcessFilters";

export type CustomProcessFilterPreset = {
  id: string;
  displayName: string;
  includeExeNames: string[];
};

export type ProcessFilterPresetSnapshot = {
  revision: string;
  initialized: boolean;
  presets: CustomProcessFilterPreset[];
  importedOrigins: string[];
};

type StoreDependencies = {
  isRustHost(): boolean;
  storage(): Pick<Storage, "getItem" | "setItem">;
  origin(): string;
  request<T>(method: string, params?: unknown): Promise<T>;
};

function clonePresets(presets: CustomProcessFilterPreset[]): CustomProcessFilterPreset[] {
  return presets.map((preset) => ({ ...preset, includeExeNames: [...preset.includeExeNames] }));
}

/** Reject a damaged source in full; never silently skip rows or claim an empty import. */
export function decodeProcessFilterPresets(raw: string): CustomProcessFilterPreset[] {
  let data: unknown;
  try {
    data = JSON.parse(raw);
  } catch {
    throw new Error("进程筛选预设数据损坏，原数据未更改。");
  }
  if (!Array.isArray(data)) throw new Error("进程筛选预设数据必须是数组，原数据未更改。");
  const ids = new Set<string>();
  return data.map((row: unknown) => {
    if (!row || typeof row !== "object") throw new Error("进程筛选预设记录损坏，原数据未更改。");
    const preset = row as Record<string, unknown>;
    if (typeof preset.id !== "string" || !preset.id.trim() || ids.has(preset.id) ||
      (preset.displayName !== undefined && typeof preset.displayName !== "string") ||
      !Array.isArray(preset.includeExeNames) || preset.includeExeNames.length === 0 ||
      !preset.includeExeNames.every((name: unknown) => typeof name === "string" && name.trim().length > 0)) {
      throw new Error("进程筛选预设 ID、名称或成员损坏，原数据未更改。");
    }
    ids.add(preset.id);
    return {
      id: preset.id,
      displayName: (preset.displayName as string | undefined) ?? "",
      includeExeNames: [...preset.includeExeNames] as string[]
    };
  });
}

function decodeSnapshot(value: ProcessFilterPresetSnapshot): ProcessFilterPresetSnapshot {
  if (!value || typeof value.revision !== "string" || !value.revision ||
    typeof value.initialized !== "boolean" || !Array.isArray(value.importedOrigins) ||
    !value.importedOrigins.every((origin) => typeof origin === "string")) {
    throw new Error("进程筛选共享存储响应无效，未保存预设。");
  }
  return { ...value, presets: decodeProcessFilterPresets(JSON.stringify(value.presets)),
    importedOrigins: [...value.importedOrigins] };
}

/** One renderer writer. Writes use the revision of its loaded snapshot, never a blind retry. */
export class ProcessFilterPresetStore {
  private snapshot: ProcessFilterPresetSnapshot | null = null;
  private localSource: string | null | undefined = undefined;
  private queue: Promise<unknown> = Promise.resolve();
  private readonly rustHost: boolean;

  constructor(private readonly deps: StoreDependencies = {
    isRustHost: isTauriClipHost,
    storage: () => window.localStorage,
    origin: () => window.location.origin,
    request: callHost
  }) {
    this.rustHost = deps.isRustHost();
  }

  private serial<T>(work: () => Promise<T>): Promise<T> {
    const result = this.queue.then(work);
    this.queue = result.catch(() => undefined);
    return result;
  }

  load(): Promise<CustomProcessFilterPreset[]> {
    return this.serial(async () => {
      // Invalidate the writer before a failed refresh can leave an older snapshot writable.
      this.snapshot = null;
      this.localSource = undefined;
      const raw = this.deps.storage().getItem(PROCESS_FILTER_PRESETS_STORAGE_KEY);
      if (!this.rustHost) {
        const presets = raw === null ? [] : decodeProcessFilterPresets(raw);
        this.localSource = raw;
        return clonePresets(presets);
      }
      let snapshot = decodeSnapshot(await this.deps.request<ProcessFilterPresetSnapshot>(
        HostBridgeMethods.ClipProcessFilterPresetsGet
      ));
      const origin = this.deps.origin();
      if (raw !== null && !snapshot.importedOrigins.includes(origin)) {
        decodeProcessFilterPresets(raw);
        snapshot = decodeSnapshot(await this.deps.request<ProcessFilterPresetSnapshot>(
          HostBridgeMethods.ClipProcessFilterPresetsImport,
          { expectedRevision: snapshot.revision, origin, sourceJson: raw }
        ));
      }
      // Missing key is a known absence in this origin, not an imported empty array.
      // The original key remains untouched even after a successful migration.
      this.snapshot = snapshot;
      return clonePresets(snapshot.presets);
    });
  }

  save(presets: CustomProcessFilterPreset[]): Promise<CustomProcessFilterPreset[]> {
    // Freeze the request at acceptance, before any asynchronous work or UI edits.
    const next = decodeProcessFilterPresets(JSON.stringify(presets));
    const revision = this.snapshot?.revision;
    const localSource = this.localSource;
    return this.serial(async () => {
      if (!this.rustHost) {
        if (localSource === undefined) throw new Error("进程筛选预设尚未成功加载，请重新打开后再保存。");
        const storage = this.deps.storage();
        if (storage.getItem(PROCESS_FILTER_PRESETS_STORAGE_KEY) !== localSource) {
          throw new Error("进程筛选预设已在另一窗口更新，请重新加载后再保存。");
        }
        const raw = JSON.stringify(next);
        storage.setItem(PROCESS_FILTER_PRESETS_STORAGE_KEY, raw);
        this.localSource = raw;
        return clonePresets(next);
      }
      if (revision === undefined || this.snapshot === null) throw new Error("进程筛选预设尚未成功加载，请重新打开后再保存。");
      if (revision !== this.snapshot.revision) throw new Error("进程筛选预设已更新，请重新加载后再保存。");
      try {
        const snapshot = decodeSnapshot(await this.deps.request<ProcessFilterPresetSnapshot>(
          HostBridgeMethods.ClipProcessFilterPresetsSave,
          { expectedRevision: revision, presets: next }
        ));
        this.snapshot = snapshot;
        return clonePresets(snapshot.presets);
      } catch (error) {
        // A timeout may have committed; a conflict may be a different renderer.
        // Require a fresh read before another edit, with no replay into localStorage.
        this.snapshot = null;
        throw error;
      }
    });
  }
}
