import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { ClipItemDto, ClipPinOverlayProviderApi, ClipPinOverlayStatusDto } from "../core/apiClient";
import { clipApi } from "../core/apiClient";
import {
  postCopyToastOverlayOpenEdit,
  postCopyToastOverlayPasteEnter,
  postCopyToastOverlaySimulateText
} from "../core/clipHostToast";
import {
  getQuickPasteRowActionLabel,
  listAutoQuickPasteRowActions,
  type QuickPasteOpenTarget,
  type QuickPasteRowAction
} from "../core/quickPasteRowActions";
import {
  canQuickPastePinOverlay,
  pinOverlayProviderLabel,
  resolveDefaultPinOverlayProvider,
  runQuickPastePinOverlay
} from "../core/quickPastePinOverlay";
import {
  ClipContextMenuOverlay,
  openClipContextMenuAt,
  useClipContextMenuDismiss,
  type ClipContextMenuEntry,
  type ClipContextMenuState
} from "./clipContextMenu";
import {
  ClipListItemFaIcon,
  faLightFolderOpen,
  faLightLink,
  faLightThumbtack,
  type FaIconGlyph
} from "./clipListItemFaIcons";
import { faLightKeyboard } from "./mainHostSidebarIcons";

export type CopyToastClipActionsProps = {
  item: ClipItemDto;
  /** Called after a focus-stealing / terminal action so the toast can dismiss. */
  onConsumed: () => void;
  onContextMenuOpenChange?: (open: boolean) => void;
  isExiting?: boolean;
  /** Register context-menu / double-click handlers for the parent toast chrome. */
  onBindChromeHandlers?: (handlers: {
    openContextMenu: (event: React.MouseEvent<HTMLElement>) => void;
    openEdit: () => void;
  }) => void;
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

async function runOpenAction(item: ClipItemDto, target: QuickPasteOpenTarget): Promise<void> {
  if (import.meta.env.DEV && !window.chrome?.webview?.postMessage) {
    console.log("[copy-toast] open", { itemId: item.id, target });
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

/**
 * Primary action bar + shared context-menu / edit handlers for copy-success toast.
 * Reuses quick-paste auto row actions (pin / simulate / open) for type-aware extras.
 */
export function CopyToastClipActions(props: CopyToastClipActionsProps): JSX.Element {
  const { item, onConsumed, onBindChromeHandlers, onContextMenuOpenChange, isExiting } = props;
  const [acting, setActing] = useState(false);
  const [pinProvider, setPinProvider] = useState<ClipPinOverlayProviderApi | null>(null);
  const [contextMenu, setContextMenu] = useState<ClipContextMenuState | null>(null);
  const contextMenuRef = useRef<HTMLDivElement>(null);
  const canPinOverlay = canQuickPastePinOverlay(item);
  const menuLeaseCallback = useRef(onContextMenuOpenChange);
  menuLeaseCallback.current = onContextMenuOpenChange;
  useLayoutEffect(() => {
    if (!contextMenu || isExiting) return;
    menuLeaseCallback.current?.(true);
    return () => menuLeaseCallback.current?.(false);
  }, [contextMenu, isExiting]);
  useLayoutEffect(() => { if (isExiting) setContextMenu(null); }, [isExiting]);

  useClipContextMenuDismiss(contextMenu, () => setContextMenu(null), contextMenuRef);

  useEffect(() => {
    if (!canPinOverlay) {
      setPinProvider(null);
      return;
    }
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
  }, [canPinOverlay]);

  const rowActions = useMemo(
    () => listAutoQuickPasteRowActions(item, { pinProvider }),
    [item, pinProvider]
  );

  const runRowAction = useCallback(
    async (action: QuickPasteRowAction): Promise<void> => {
      if (!item.id || acting) {
        return;
      }
      setActing(true);
      try {
        if (action.kind === "pin") {
          await runQuickPastePinOverlay(item.id, action.provider);
          onConsumed();
          return;
        }
        if (action.kind === "simulate") {
          postCopyToastOverlaySimulateText(item.id);
          onConsumed();
          return;
        }
        await runOpenAction(item, action.target);
        onConsumed();
      } catch (error) {
        console.warn("[copy-toast] row action failed", error);
        setActing(false);
      }
    },
    [acting, item, onConsumed]
  );

  const pasteItem = useCallback(async (): Promise<void> => {
    if (!item.id || acting) {
      return;
    }
    setActing(true);
    try {
      await clipApi.paste(item.id);
      onConsumed();
    } catch (error) {
      console.warn("[copy-toast] paste failed", error);
      setActing(false);
    }
  }, [acting, item.id, onConsumed]);

  const pasteEnter = useCallback((): void => {
    if (!item.id || acting) {
      return;
    }
    setActing(true);
    postCopyToastOverlayPasteEnter(item.id);
    onConsumed();
  }, [acting, item.id, onConsumed]);

  const copyItem = useCallback(async (): Promise<void> => {
    if (!item.id || acting) {
      return;
    }
    setActing(true);
    try {
      await clipApi.copy([item.id]);
    } catch (error) {
      console.warn("[copy-toast] copy failed", error);
    } finally {
      setActing(false);
    }
  }, [acting, item.id]);

  const favoriteItem = useCallback(async (): Promise<void> => {
    if (!item.id || acting) {
      return;
    }
    setActing(true);
    try {
      await clipApi.favorite(item.id);
    } catch (error) {
      console.warn("[copy-toast] favorite failed", error);
    } finally {
      setActing(false);
    }
  }, [acting, item.id]);

  const openEdit = useCallback((): void => {
    if (!item.id) {
      return;
    }
    postCopyToastOverlayOpenEdit(item.id);
    onConsumed();
  }, [item.id, onConsumed]);

  const revealItem = useCallback(async (): Promise<void> => {
    if (!item.id || acting) {
      return;
    }
    if (item.kind !== "FileClipItem" && item.kind !== "ImageClipItem") {
      return;
    }
    setActing(true);
    try {
      await clipApi.reveal(item.id, "folder");
      onConsumed();
    } catch (error) {
      console.warn("[copy-toast] reveal failed", error);
      setActing(false);
    }
  }, [acting, item.id, item.kind, onConsumed]);

  const openContextMenu = useCallback(
    (event: React.MouseEvent<HTMLElement>): void => {
      event.preventDefault();
      event.stopPropagation();
      const entries: ClipContextMenuEntry[] = [
        {
          kind: "action",
          key: "paste",
          label: "粘贴",
          layout: "tile",
          onClick: () => {
            setContextMenu(null);
            void pasteItem();
          }
        },
        {
          kind: "action",
          key: "paste-enter",
          label: "粘贴并回车",
          layout: "tile",
          tileLabel: "回车粘贴",
          onClick: () => {
            setContextMenu(null);
            pasteEnter();
          }
        },
        {
          kind: "action",
          key: "copy",
          label: "再次复制",
          layout: "tile",
          tileLabel: "复制",
          onClick: () => {
            setContextMenu(null);
            void copyItem();
          }
        },
        { kind: "separator", key: "sep-1" },
        {
          kind: "action",
          key: "edit",
          label: "编辑",
          onClick: () => {
            setContextMenu(null);
            openEdit();
          }
        },
        {
          kind: "action",
          key: "favorite",
          label: "收藏",
          onClick: () => {
            setContextMenu(null);
            void favoriteItem();
          }
        }
      ];

      for (const action of rowActions) {
        const label = getQuickPasteRowActionLabel(action);
        const title =
          action.kind === "pin" ? `${pinOverlayProviderLabel(action.provider)} ${label}` : label;
        entries.push({
          kind: "action",
          key: `row-${action.kind}-${action.shortcutKey}`,
          label: title,
          onClick: () => {
            setContextMenu(null);
            void runRowAction(action);
          }
        });
      }

      if (item.kind === "FileClipItem" || item.kind === "ImageClipItem") {
        entries.push({
          kind: "action",
          key: "reveal",
          label: "打开所在文件夹",
          onClick: () => {
            setContextMenu(null);
            void revealItem();
          }
        });
      }

      setContextMenu(openClipContextMenuAt(event, entries));
    },
    [
      copyItem,
      favoriteItem,
      item.kind,
      openEdit,
      pasteEnter,
      pasteItem,
      revealItem,
      rowActions,
      runRowAction
    ]
  );

  useEffect(() => {
    onBindChromeHandlers?.({ openContextMenu, openEdit });
  }, [onBindChromeHandlers, openContextMenu, openEdit]);

  return (
    <>
      <div className="cliphost-toast__actions" role="toolbar" aria-label="复制后快捷操作">
        <button
          type="button"
          className="cliphost-toast__action cliphost-toast__action--primary"
          disabled={acting || !item.id}
          onClick={() => {
            void pasteItem();
          }}
        >
          粘贴
        </button>
        {rowActions.map((action) => {
          const label = getQuickPasteRowActionLabel(action);
          const title =
            action.kind === "pin" ? `${pinOverlayProviderLabel(action.provider)} ${label}` : label;
          return (
            <button
              key={`${action.kind}-${action.shortcutKey}`}
              type="button"
              className="cliphost-toast__action"
              disabled={acting}
              title={title}
              aria-label={title}
              onClick={() => {
                void runRowAction(action);
              }}
            >
              <ClipListItemFaIcon glyph={actionIcon(action)} className="cliphost-toast__action-icon" />
              <span>{label}</span>
            </button>
          );
        })}
      </div>
      <ClipContextMenuOverlay menu={contextMenu} onDismiss={() => setContextMenu(null)} menuRef={contextMenuRef} ariaLabel="复制后更多操作" />
    </>
  );
}
