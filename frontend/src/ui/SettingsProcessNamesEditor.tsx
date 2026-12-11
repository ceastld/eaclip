import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { JSX } from "react";
import { createPortal } from "react-dom";
import { clipApi, type ClipSourceProcessOptionDto } from "../core/apiClient";
import {
  displaySettingsProcessToken,
  joinSettingsProcessNames,
  normalizeSettingsProcessToken,
  splitSettingsProcessNames
} from "../core/settingsProcessNames";
import { IconControl } from "./IconControl";

type MenuLayout = {
  top: number;
  left: number;
  width: number;
  maxHeight: number;
  placement: "below" | "above";
};

const MENU_GAP_PX = 4;
const VIEWPORT_MARGIN_PX = 8;

function computeMenuLayout(trigger: HTMLElement, menuHeightEstimate: number): MenuLayout {
  const rect = trigger.getBoundingClientRect();
  const width = Math.max(rect.width, 280);
  const left = Math.min(
    Math.max(VIEWPORT_MARGIN_PX, rect.left),
    window.innerWidth - VIEWPORT_MARGIN_PX - width
  );

  const spaceBelow = window.innerHeight - rect.bottom - MENU_GAP_PX - VIEWPORT_MARGIN_PX;
  const spaceAbove = rect.top - MENU_GAP_PX - VIEWPORT_MARGIN_PX;
  const placement = spaceBelow >= Math.min(menuHeightEstimate, 200) || spaceBelow >= spaceAbove ? "below" : "above";

  const maxHeight = placement === "below" ? Math.max(160, spaceBelow) : Math.max(160, spaceAbove);
  const top =
    placement === "below"
      ? rect.bottom + MENU_GAP_PX
      : Math.max(VIEWPORT_MARGIN_PX, rect.top - MENU_GAP_PX - Math.min(menuHeightEstimate, maxHeight));

  return { top, left, width, maxHeight, placement };
}

type SettingsProcessNamesEditorProps = {
  value: string;
  onChange: (value: string) => void;
  ariaLabel: string;
  stretchClass: string;
  connected: boolean;
};

export function SettingsProcessNamesEditor(props: SettingsProcessNamesEditorProps): JSX.Element {
  const { value, onChange, ariaLabel, stretchClass, connected } = props;
  const selected = useMemo(() => splitSettingsProcessNames(value), [value]);
  const selectedSet = useMemo(() => new Set(selected), [selected]);

  const [open, setOpen] = useState(false);
  const [menuLayout, setMenuLayout] = useState<MenuLayout | null>(null);
  const [search, setSearch] = useState("");
  const [options, setOptions] = useState<ClipSourceProcessOptionDto[]>([]);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState("");

  const rootRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);

  const closeMenu = useCallback((): void => {
    setOpen(false);
  }, []);

  const updateMenuLayout = useCallback((): void => {
    const trigger = triggerRef.current;
    if (!trigger) {
      return;
    }
    setMenuLayout(computeMenuLayout(trigger, 280));
  }, []);

  useLayoutEffect(() => {
    if (!open) {
      return;
    }
    updateMenuLayout();
  }, [open, options.length, updateMenuLayout]);

  useEffect(() => {
    if (!open) {
      return undefined;
    }

    const onPointerDown = (event: MouseEvent): void => {
      const target = event.target as Node | null;
      if (!target) {
        return;
      }
      if (rootRef.current?.contains(target) || menuRef.current?.contains(target)) {
        return;
      }
      closeMenu();
    };

    const onKeyDown = (event: KeyboardEvent): void => {
      if (event.key === "Escape") {
        closeMenu();
      }
    };

    window.addEventListener("mousedown", onPointerDown, true);
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.removeEventListener("mousedown", onPointerDown, true);
      window.removeEventListener("keydown", onKeyDown, true);
    };
  }, [open, closeMenu]);

  useEffect(() => {
    if (!open) {
      return undefined;
    }
    const timer = window.setTimeout(() => searchRef.current?.focus(), 0);
    return () => window.clearTimeout(timer);
  }, [open]);

  useEffect(() => {
    if (!open || !connected) {
      return undefined;
    }

    let cancelled = false;
    const timer = window.setTimeout(() => {
      setLoading(true);
      setLoadError("");
      void clipApi
        .searchSettingsProcessOptions(search, 50)
        .then((rows) => {
          if (!cancelled) {
            setOptions(rows);
          }
        })
        .catch((err: unknown) => {
          if (!cancelled) {
            setOptions([]);
            setLoadError((err as Error)?.message ?? "加载失败");
          }
        })
        .finally(() => {
          if (!cancelled) {
            setLoading(false);
          }
        });
    }, search ? 180 : 0);

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [open, connected, search]);

  const addProcess = useCallback(
    (exeName: string): void => {
      const token = normalizeSettingsProcessToken(exeName);
      if (!token || selectedSet.has(token)) {
        return;
      }
      onChange(joinSettingsProcessNames([...selected, token]));
      closeMenu();
    },
    [closeMenu, onChange, selected, selectedSet]
  );

  const removeProcess = useCallback(
    (token: string): void => {
      onChange(joinSettingsProcessNames(selected.filter((x) => x !== token)));
    },
    [onChange, selected]
  );

  const openMenu = (): void => {
    if (!connected) {
      return;
    }
    setSearch("");
    setOptions([]);
    setLoadError("");
    setOpen(true);
  };

  const sc = stretchClass;
  return (
    <div
      ref={rootRef}
      className={["settings-process-names-row", sc === "settings-control-stretch" ? "settings-process-names-row--stretch" : ""]
        .filter(Boolean)
        .join(" ")}
    >
      <div className="settings-process-names-chips" aria-label={ariaLabel}>
        {selected.length === 0 ? (
          <span className="settings-process-names-empty">未添加额外进程</span>
        ) : (
          selected.map((token) => (
            <span key={token} className="settings-process-name-chip">
              <IconControl proc={token} size={14} />
              <span className="settings-process-name-chip-label">{displaySettingsProcessToken(token)}</span>
              <button
                type="button"
                className="settings-process-name-chip-remove"
                aria-label={`移除 ${token}`}
                onClick={() => removeProcess(token)}
              >
                ×
              </button>
            </span>
          ))
        )}
      </div>
      <button
        ref={triggerRef}
        type="button"
        className="settings-folder-browse"
        disabled={!connected}
        aria-expanded={open}
        aria-haspopup="listbox"
        onClick={openMenu}
      >
        添加…
      </button>

      {open && menuLayout
        ? createPortal(
            <div
              ref={menuRef}
              className="settings-process-names-menu"
              role="listbox"
              aria-label="选择进程"
              data-clip-portal-overlay=""
              style={{
                top: menuLayout.top,
                left: menuLayout.left,
                width: menuLayout.width,
                maxHeight: menuLayout.maxHeight
              }}
            >
              <div className="settings-process-names-menu-search">
                <input
                  ref={searchRef}
                  className="settings-control-input"
                  type="search"
                  placeholder="筛选进程名…"
                  value={search}
                  onChange={(e) => setSearch(e.target.value)}
                  aria-label="筛选进程"
                />
              </div>
              <div className="settings-process-names-menu-list">
                {loading ? <p className="settings-process-names-menu-muted">加载中…</p> : null}
                {!loading && loadError ? (
                  <p className="settings-process-names-menu-error">{loadError}</p>
                ) : null}
                {!loading && !loadError && options.length === 0 ? (
                  <p className="settings-process-names-menu-muted">无匹配进程</p>
                ) : null}
                {!loading &&
                  !loadError &&
                  options.map((row) => {
                    const token = normalizeSettingsProcessToken(row.exeName);
                    const already = selectedSet.has(token);
                    return (
                      <button
                        key={row.exeName}
                        type="button"
                        role="option"
                        aria-selected={already}
                        disabled={already}
                        className={["settings-process-names-menu-option", already ? "is-added" : ""]
                          .filter(Boolean)
                          .join(" ")}
                        onMouseDown={(event) => event.preventDefault()}
                        onClick={() => addProcess(row.exeName)}
                      >
                        <IconControl proc={row.exeName} size={16} />
                        <span className="settings-process-names-menu-option-label">{row.exeName}</span>
                        {row.itemCount > 0 ? (
                          <span className="settings-process-names-menu-option-meta">
                            {row.itemCount} 条
                            {row.lastSeen ? ` · ${row.lastSeen.slice(0, 10)}` : ""}
                          </span>
                        ) : (
                          <span className="settings-process-names-menu-option-meta">建议</span>
                        )}
                      </button>
                    );
                  })}
              </div>
            </div>,
            document.body
          )
        : null}
    </div>
  );
}
