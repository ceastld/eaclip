import { useCallback, useRef, useState, type MouseEvent as ReactMouseEvent } from "react";
import { clipApi } from "./apiClient";
import type { ClipContextMenuState } from "../ui/clipContextMenu";
import { openClipContextMenuAt } from "../ui/clipContextMenu";
import { buildPanelShellContextMenuEntries } from "../ui/panelContextMenu";
import type { PanelAddDialogKind } from "../ui/PanelFavoriteAddDialogs";

export type UsePanelFavoriteShellMenuOptions = {
  addTargetFolderId: string;
  onAfterMutation: () => void | Promise<void>;
  setContextMenu: (menu: ClipContextMenuState | null) => void;
  onError?: (message: string) => void;
};

export type UsePanelFavoriteShellMenuResult = {
  addDialog: PanelAddDialogKind;
  addLoading: boolean;
  addDialogError: string;
  addTextDraft: string;
  addBatchDraft: string;
  addFolderTitle: string;
  setAddTextDraft: (value: string) => void;
  setAddBatchDraft: (value: string) => void;
  setAddFolderTitle: (value: string) => void;
  closeAddDialog: () => void;
  submitAddText: () => void;
  submitAddBatch: () => void;
  submitAddFolder: () => void;
  openShellContextMenu: (event: ReactMouseEvent<HTMLElement>) => void;
  /** Opens the add-folder dialog; optional parent overrides <c>addTargetFolderId</c> for this action. */
  openAddFolderDialog: (parentId?: string) => void;
};

export function usePanelFavoriteShellMenu(
  options: UsePanelFavoriteShellMenuOptions
): UsePanelFavoriteShellMenuResult {
  const { addTargetFolderId, onAfterMutation, setContextMenu, onError } = options;
  const dismissMenu = useCallback(() => setContextMenu(null), [setContextMenu]);
  const addParentOverrideRef = useRef<string | null>(null);

  const resolveAddParentId = useCallback(
    () => addParentOverrideRef.current ?? addTargetFolderId,
    [addTargetFolderId]
  );

  const [addDialog, setAddDialog] = useState<PanelAddDialogKind>(null);
  const [addLoading, setAddLoading] = useState(false);
  const [addDialogError, setAddDialogError] = useState("");
  const [addTextDraft, setAddTextDraft] = useState("");
  const [addBatchDraft, setAddBatchDraft] = useState("");
  const [addFolderTitle, setAddFolderTitle] = useState("");

  const reportError = useCallback(
    (err: unknown) => {
      onError?.(err instanceof Error ? err.message : String(err));
    },
    [onError]
  );

  const refreshAfterAdd = useCallback(async () => {
    await onAfterMutation();
  }, [onAfterMutation]);

  const closeAddDialog = useCallback(() => {
    if (addLoading) {
      return;
    }
    addParentOverrideRef.current = null;
    setAddDialog(null);
    setAddDialogError("");
    setAddTextDraft("");
    setAddBatchDraft("");
    setAddFolderTitle("");
  }, [addLoading]);

  const submitAddPaths = useCallback(
    async (paths: string[]) => {
      if (paths.length === 0 || !addTargetFolderId) {
        return;
      }
      try {
        setAddLoading(true);
        setAddDialogError("");
        const result = await clipApi.addFavoritePaths({ paths, parentId: addTargetFolderId });
        if (!result.ok || result.count < 1) {
          setAddDialogError("未能添加所选路径");
          return;
        }
        await refreshAfterAdd();
      } catch (e) {
        reportError(e);
      } finally {
        setAddLoading(false);
      }
    },
    [addTargetFolderId, refreshAfterAdd, reportError]
  );

  const submitAddText = useCallback(() => {
    void (async () => {
      const body = addTextDraft.trim();
      if (!body || !addTargetFolderId) {
        setAddDialogError("请输入要收藏的文本");
        return;
      }
      try {
        setAddLoading(true);
        setAddDialogError("");
        const result = await clipApi.addFavoriteTextItems({
          text: body,
          lineByLine: false,
          parentId: addTargetFolderId
        });
        if (!result.ok || result.count < 1) {
          setAddDialogError("未能添加文本");
          return;
        }
        setAddDialog(null);
        setAddTextDraft("");
        await refreshAfterAdd();
      } catch (e) {
        setAddDialogError(e instanceof Error ? e.message : String(e));
      } finally {
        setAddLoading(false);
      }
    })();
  }, [addTargetFolderId, addTextDraft, refreshAfterAdd]);

  const submitAddBatch = useCallback(() => {
    void (async () => {
      const body = addBatchDraft.trim();
      if (!body || !addTargetFolderId) {
        setAddDialogError("请输入要收藏的文本");
        return;
      }
      try {
        setAddLoading(true);
        setAddDialogError("");
        const result = await clipApi.addFavoriteTextItems({
          text: body,
          lineByLine: true,
          parentId: addTargetFolderId
        });
        if (!result.ok || result.count < 1) {
          setAddDialogError("未能添加文本");
          return;
        }
        setAddDialog(null);
        setAddBatchDraft("");
        await refreshAfterAdd();
      } catch (e) {
        setAddDialogError(e instanceof Error ? e.message : String(e));
      } finally {
        setAddLoading(false);
      }
    })();
  }, [addBatchDraft, addTargetFolderId, refreshAfterAdd]);

  const openAddFolderDialog = useCallback((parentId?: string) => {
    addParentOverrideRef.current = parentId?.trim() ? parentId.trim() : null;
    setAddDialogError("");
    setAddFolderTitle("");
    setAddDialog("folder");
  }, []);

  const submitAddFolder = useCallback(() => {
    void (async () => {
      const parentId = resolveAddParentId();
      if (!parentId) {
        return;
      }
      try {
        setAddLoading(true);
        setAddDialogError("");
        await clipApi.addFavoriteFolder({ title: addFolderTitle.trim(), parentId });
        addParentOverrideRef.current = null;
        setAddDialog(null);
        setAddFolderTitle("");
        await refreshAfterAdd();
      } catch (e) {
        setAddDialogError(e instanceof Error ? e.message : String(e));
      } finally {
        setAddLoading(false);
      }
    })();
  }, [addFolderTitle, refreshAfterAdd, resolveAddParentId]);

  const openShellContextMenu = useCallback(
    (event: ReactMouseEvent<HTMLElement>) => {
      event.preventDefault();
      void (async () => {
        let clipboardOptions: Awaited<
          ReturnType<typeof clipApi.getFavoriteClipboardPasteOptions>
        >["options"] = [];
        try {
          const preview = await clipApi.getFavoriteClipboardPasteOptions();
          clipboardOptions = preview.options ?? [];
        } catch {
          clipboardOptions = [];
        }

        const entries = buildPanelShellContextMenuEntries({
          close: dismissMenu,
          clipboardOptions,
          onPasteClipboard: (optionKey) => {
            dismissMenu();
            void (async () => {
              try {
                const result = await clipApi.addFavoriteFromClipboard({
                  parentId: addTargetFolderId,
                  optionKey
                });
                if (!result.ok || result.count < 1) {
                  onError?.("剪贴板中没有可添加的内容");
                  return;
                }
                await refreshAfterAdd();
              } catch (e) {
                reportError(e);
              }
            })();
          },
          onAddText: () => {
            dismissMenu();
            setAddDialogError("");
            setAddTextDraft("");
            setAddDialog("text");
          },
          onAddFavoriteFolder: () => {
            dismissMenu();
            setAddDialogError("");
            setAddFolderTitle("");
            setAddDialog("folder");
          },
          onAddBatchText: () => {
            dismissMenu();
            setAddDialogError("");
            setAddBatchDraft("");
            setAddDialog("batch");
          },
          onAddLink: () => {
            dismissMenu();
            void (async () => {
              try {
                setAddLoading(true);
                await clipApi.addFavoriteLink({ parentId: addTargetFolderId });
                await refreshAfterAdd();
              } catch (e) {
                reportError(e);
              } finally {
                setAddLoading(false);
              }
            })();
          },
          onAddFiles: () => {
            dismissMenu();
            void (async () => {
              try {
                const pick = await clipApi.pickFiles();
                if (pick.cancelled || pick.paths.length === 0) {
                  return;
                }
                await submitAddPaths(pick.paths);
              } catch (e) {
                reportError(e);
              }
            })();
          },
          onAddDirectories: () => {
            dismissMenu();
            void (async () => {
              try {
                const pick = await clipApi.pickDirectories();
                if (pick.cancelled || pick.paths.length === 0) {
                  return;
                }
                await submitAddPaths(pick.paths);
              } catch (e) {
                reportError(e);
              }
            })();
          },
          onAddActionHint: () => {
            dismissMenu();
            onError?.("请从 Quicker 面板上拖拽添加动作");
          },
          onRefresh: () => {
            dismissMenu();
            void refreshAfterAdd();
          }
        });

        setContextMenu(openClipContextMenuAt(event, entries));
      })();
    },
    [addTargetFolderId, dismissMenu, onError, refreshAfterAdd, reportError, setContextMenu, submitAddPaths]
  );

  return {
    addDialog,
    addLoading,
    addDialogError,
    addTextDraft,
    addBatchDraft,
    addFolderTitle,
    setAddTextDraft,
    setAddBatchDraft,
    setAddFolderTitle,
    closeAddDialog,
    submitAddText,
    submitAddBatch,
    submitAddFolder,
    openShellContextMenu,
    openAddFolderDialog
  };
}
