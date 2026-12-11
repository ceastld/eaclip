import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { ClipItemDto, ClipPinOverlayProviderApi, ClipPinOverlayStatusDto } from "../core/apiClient";
import { acquireSharedClipWebSession, clipApi, releaseSharedClipWebSession } from "../core/apiClient";
import { getExecutionSourceHandle } from "../core/clipHostExecutionContext";
import { postQuickPasteSimulateText } from "../core/clipHostWindowBridge";
import {
  getQuickPasteRowActionLabel,
  listAutoQuickPasteRowActions,
  type QuickPasteOpenTarget,
  type QuickPasteRowAction
} from "../core/quickPasteRowActions";
import {
  pinOverlayProviderLabel,
  resolveDefaultPinOverlayProvider,
  runQuickPastePinOverlay
} from "../core/quickPastePinOverlay";
import {
  ClipListItemFaIcon,
  faLightFolderOpen,
  faLightLink,
  faLightThumbtack
} from "./clipListItemFaIcons";
import { faLightKeyboard } from "./mainHostSidebarIcons";
import { QuickPasteDetailPreview } from "./QuickPasteDetailPreview";
import { QuickPasteItemRow } from "./QuickPasteItemRow";

const LIST_TAKE = 12;

export type SuperHubClipboardPanelProps = {
  onDismiss: () => void;
  onStatus?: (message: string) => void;
};

function actionIcon(action: QuickPasteRowAction) {
  if (action.kind === "pin") {
    return faLightThumbtack;
  }
  if (action.kind === "simulate") {
    return faLightKeyboard;
  }
  return action.target.kind === "uri" ? faLightLink : faLightFolderOpen;
}

async function runOpenAction(item: ClipItemDto, target: QuickPasteOpenTarget): Promise<void> {
  if (import.meta.env.DEV && !window.chrome?.webview?.postMessage) {
    console.log("[super-hub-clipboard] open", { itemId: item.id, target });
    return;
  }
  if (target.kind === "uri") {
    await clipApi.openShellUri(target.uri);
    return;
  }
  if (item.id && (item.kind === "FileClipItem" || item.kind === "ImageClipItem")) {
    await clipApi.openClipItemPath(item.id, target.path);
    return;
  }
  await clipApi.openShellPath(target.path);
}

async function ensureClipWebSession(): Promise<string> {
  return acquireSharedClipWebSession();
}

/** Super Hub clipboard category: list + large preview + action buttons (not menu-tree). */
export function SuperHubClipboardPanel(props: SuperHubClipboardPanelProps): JSX.Element {
  const { onDismiss, onStatus } = props;
  const rootRef = useRef<HTMLDivElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const onStatusRef = useRef(onStatus);
  onStatusRef.current = onStatus;
  const [items, setItems] = useState<ClipItemDto[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [acting, setActing] = useState(false);
  const [pinProvider, setPinProvider] = useState<ClipPinOverlayProviderApi | null>(null);

  const selectedIndex = useMemo(() => {
    if (!selectedId) {
      return 0;
    }
    const idx = items.findIndex((item) => item.id === selectedId);
    return idx >= 0 ? idx : 0;
  }, [items, selectedId]);

  const selected = items[selectedIndex] ?? null;

  const extraActions = useMemo(
    () => (selected ? listAutoQuickPasteRowActions(selected, { pinProvider }) : []),
    [selected, pinProvider]
  );

  useEffect(() => {
    let cancelled = false;
    let holdingSession = false;

    void (async () => {
      setLoading(true);
      try {
        await ensureClipWebSession();
        holdingSession = true;
        if (cancelled) {
          releaseSharedClipWebSession();
          holdingSession = false;
          return;
        }

        const page = await clipApi.list("", "all", 0, LIST_TAKE);
        if (cancelled) {
          return;
        }
        const next = page.items ?? [];
        setItems(next);
        setSelectedId(next[0]?.id ?? null);
        onStatusRef.current?.(next.length > 0 ? `剪贴板 · ${next.length} 项` : "剪贴板为空");
      } catch (err) {
        if (cancelled) {
          return;
        }
        setItems([]);
        setSelectedId(null);
        onStatusRef.current?.((err as Error).message || "加载剪贴板失败");
      } finally {
        if (!cancelled) {
          setLoading(false);
        }
      }
    })();

    return () => {
      cancelled = true;
      if (holdingSession) {
        releaseSharedClipWebSession();
        holdingSession = false;
      }
    };
  }, []);

  useEffect(() => {
    let cancelled = false;
    void clipApi
      .getPinOverlayStatus()
      .then((status: ClipPinOverlayStatusDto) => {
        if (!cancelled) {
          setPinProvider(resolveDefaultPinOverlayProvider(status));
        }
      })
      .catch(() => {
        if (!cancelled) {
          setPinProvider(null);
        }
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const selectByOffset = useCallback(
    (delta: number): void => {
      if (items.length === 0 || delta === 0) {
        return;
      }
      const next = (selectedIndex + delta + items.length * 8) % items.length;
      setSelectedId(items[next]?.id ?? null);
    },
    [items, selectedIndex]
  );

  const pasteItem = useCallback(
    async (item: ClipItemDto | null): Promise<void> => {
      if (!item?.id || acting) {
        return;
      }
      setActing(true);
      try {
        const sourceHandle = getExecutionSourceHandle();
        if (sourceHandle != null) {
          await clipApi.multiPaste({
            ids: [item.id],
            mode: "selection",
            sourceHandle
          });
        } else {
          await clipApi.paste(item.id);
        }
        onStatus?.(`已粘贴：${(item.displayText || item.title || "").slice(0, 40)}`);
        onDismiss();
      } catch (err) {
        onStatus?.((err as Error).message || "粘贴失败");
        setActing(false);
      }
    },
    [acting, onDismiss, onStatus]
  );

  const pasteSelected = useCallback(async (): Promise<void> => {
    await pasteItem(selected);
  }, [pasteItem, selected]);

  const copySelected = useCallback(async (): Promise<void> => {
    if (!selected?.id || acting) {
      return;
    }
    setActing(true);
    try {
      await clipApi.copy([selected.id]);
      onStatus?.("已复制到系统剪贴板");
    } catch (err) {
      onStatus?.((err as Error).message || "复制失败");
    } finally {
      setActing(false);
    }
  }, [acting, onStatus, selected]);

  const deleteSelected = useCallback(async (): Promise<void> => {
    if (!selected?.id || acting) {
      return;
    }
    const id = selected.id;
    const idx = selectedIndex;
    setActing(true);
    try {
      await clipApi.delete(id);
      setItems((prev) => {
        const next = prev.filter((item) => item.id !== id);
        const neighbor = next[Math.min(idx, Math.max(0, next.length - 1))];
        setSelectedId(neighbor?.id ?? null);
        onStatus?.(next.length > 0 ? `已删除 · 剩余 ${next.length}` : "剪贴板为空");
        return next;
      });
    } catch (err) {
      onStatus?.((err as Error).message || "删除失败");
    } finally {
      setActing(false);
    }
  }, [acting, onStatus, selected, selectedIndex]);

  const runExtraAction = useCallback(
    async (action: QuickPasteRowAction): Promise<void> => {
      if (!selected?.id || acting) {
        return;
      }
      setActing(true);
      try {
        if (action.kind === "pin") {
          await runQuickPastePinOverlay(selected.id, action.provider);
          onStatus?.(`${pinOverlayProviderLabel(action.provider)} 贴图`);
          return;
        }
        if (action.kind === "simulate") {
          if (import.meta.env.DEV && !window.chrome?.webview?.postMessage) {
            console.log("[super-hub-clipboard] simulateText", { itemId: selected.id });
            onDismiss();
            return;
          }
          postQuickPasteSimulateText(selected.id);
          onDismiss();
          return;
        }
        await runOpenAction(selected, action.target);
        onDismiss();
      } catch (err) {
        onStatus?.((err as Error).message || "操作失败");
      } finally {
        setActing(false);
      }
    },
    [acting, onDismiss, onStatus, selected]
  );

  useEffect(() => {
    if (!selectedId || !listRef.current) {
      return;
    }
    const row = listRef.current.querySelector<HTMLElement>(
      `.super-hub-clipboard__row.is-selected`
    );
    row?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [selectedId, selectedIndex]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent): void => {
      if (items.length === 0) {
        return;
      }
      if (e.key === "ArrowDown") {
        e.preventDefault();
        selectByOffset(1);
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        selectByOffset(-1);
      } else if (e.key === "Enter") {
        e.preventDefault();
        void pasteSelected();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [items.length, pasteSelected, selectByOffset]);

  return (
    <div
      ref={rootRef}
      className="super-hub-clipboard"
      onMouseDown={(e) => e.stopPropagation()}
    >
      <div className="super-hub-clipboard__list-pane">
        {loading ? (
          <div className="super-hub-clipboard__empty">加载中…</div>
        ) : items.length === 0 ? (
          <div className="super-hub-clipboard__empty">暂无剪贴板条目</div>
        ) : (
          <div
            ref={listRef}
            className="super-hub-clipboard__list"
            role="listbox"
            aria-label="剪贴板条目"
          >
            {items.map((item, index) => (
              <div
                key={item.id || `clip-${index}`}
                className={[
                  "super-hub-clipboard__row",
                  item.id === selectedId ? "is-selected" : ""
                ]
                  .filter(Boolean)
                  .join(" ")}
                role="option"
                aria-selected={item.id === selectedId}
                onMouseEnter={() => {
                  if (item.id) {
                    setSelectedId(item.id);
                  }
                }}
                onClick={() => {
                  void pasteItem(item);
                }}
              >
                <QuickPasteItemRow
                  item={item}
                  displayNumber={index + 1}
                  isPinnedIndex={false}
                  active={item.id === selectedId}
                />
              </div>
            ))}
          </div>
        )}
      </div>

      <div className="super-hub-clipboard__detail">
        <div className="super-hub-clipboard__actions" role="toolbar" aria-label="剪贴板操作">
          <button
            type="button"
            className="super-hub-clipboard__btn super-hub-clipboard__btn--primary"
            disabled={!selected || acting}
            onClick={() => {
              void pasteSelected();
            }}
          >
            粘贴
          </button>
          <button
            type="button"
            className="super-hub-clipboard__btn"
            disabled={!selected || acting}
            onClick={() => {
              void copySelected();
            }}
          >
            复制
          </button>
          <button
            type="button"
            className="super-hub-clipboard__btn super-hub-clipboard__btn--danger"
            disabled={!selected || acting}
            onClick={() => {
              void deleteSelected();
            }}
          >
            删除
          </button>
          {extraActions.map((action) => {
            const label = getQuickPasteRowActionLabel(action);
            const title =
              action.kind === "pin" ? `${pinOverlayProviderLabel(action.provider)} ${label}` : label;
            return (
              <button
                key={`${action.kind}-${action.shortcutKey}`}
                type="button"
                className="super-hub-clipboard__btn"
                disabled={acting}
                title={title}
                onClick={() => {
                  void runExtraAction(action);
                }}
              >
                <ClipListItemFaIcon glyph={actionIcon(action)} className="super-hub-clipboard__btn-icon" />
                <span>{label}</span>
              </button>
            );
          })}
        </div>

        <div className="super-hub-clipboard__preview">
          {selected ? (
            <QuickPasteDetailPreview
              item={selected}
              armedAction={null}
              maxHeightPx={Math.min(Math.round(window.innerHeight * 0.56), 520)}
              pinProvider={pinProvider}
              showActions={false}
            />
          ) : (
            <div className="super-hub-clipboard__empty">选择左侧条目预览</div>
          )}
        </div>

        <p className="super-hub-clipboard__hint">
          悬停 / ↑↓ 预览 · 单击或 Enter 粘贴并关闭 · Esc 关闭
          {acting ? " · 处理中…" : ""}
        </p>
      </div>
    </div>
  );
}
