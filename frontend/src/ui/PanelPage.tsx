import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { clipApi, type PanelLayoutResponse, type PanelNavEntryDto } from "../core/apiClient";
import { isClipHostWebView } from "../core/clipHostEnvironment";
import {
  FAVOR_FOLDER_PICKER_HOME_ID,
  flattenPanelNavToPickerRows,
  resolvePanelRootForFolder,
  resolvePickerSelectionId,
  type FavorFolderPickerRow
} from "../core/favorFolderPickerUtils";
import { collectNavFolderIds } from "../core/panelNavTreeUtils";
import { usePanelNavWidth } from "../core/usePanelNavWidth";
import { usePanelOverviewNavVisible } from "../core/usePanelOverviewNavVisible";
import { FavorFolderPickerPopup } from "./FavorFolderPickerPopup";
import { PanelContent } from "./PanelContent";
import { PanelOverviewSidebar } from "./PanelOverviewSidebar";

const OVERVIEW_NAV_PREF_KEY = "clip.panel.overviewNavVisible";

function readOverviewNavPreferredVisible(): boolean {
  try {
    const raw = window.localStorage.getItem(OVERVIEW_NAV_PREF_KEY);
    if (raw == null) {
      return false;
    }
    return raw === "1" || raw === "true";
  } catch {
    return false;
  }
}

function writeOverviewNavPreferredVisible(visible: boolean): void {
  try {
    window.localStorage.setItem(OVERVIEW_NAV_PREF_KEY, visible ? "1" : "0");
  } catch {
    // ignore quota / private mode
  }
}

function isPanelHostEmbed(searchParams: URLSearchParams): boolean {
  return searchParams.get("embed") === "1" || isClipHostWebView();
}

export function PanelPage(): JSX.Element {
  const [searchParams, setSearchParams] = useSearchParams();
  const hostEmbed = isPanelHostEmbed(searchParams);
  const embedFavorId = searchParams.get("favorId") ?? "";
  const folderId = searchParams.get("folderId");

  const [layout, setLayout] = useState<PanelLayoutResponse | null>(null);
  const [loadError, setLoadError] = useState("");
  const [loading, setLoading] = useState(true);
  const overviewRef = useRef<HTMLDivElement | null>(null);
  const { navWidth, onSplitterPointerDown } = usePanelNavWidth();
  const showOverviewNav = usePanelOverviewNavVisible(overviewRef, navWidth);
  const [preferredNavVisible, setPreferredNavVisible] = useState(readOverviewNavPreferredVisible);

  /** Local selection updates immediately so the sidebar does not wait on URL / content reload. */
  const [selection, setSelection] = useState<{ favorId: string; folderId: string | null }>({
    favorId: "",
    folderId: null
  });
  const [selectionReady, setSelectionReady] = useState(false);
  const [itemDragOverNavId, setItemDragOverNavId] = useState<string | null>(null);
  const [itemDragActive, setItemDragActive] = useState(false);

  const isMultiRoot = layout?.mode === "multiRoot";

  const panelFavorId = hostEmbed
    ? selection.favorId || embedFavorId
    : selection.favorId ||
      (isMultiRoot ? searchParams.get("favorId") : layout?.defaultFavorItemId) ||
      layout?.defaultFavorItemId ||
      "";

  const activeFolderId = selectionReady
    ? selection.folderId
    : folderId && folderId !== panelFavorId
      ? folderId
      : null;

  const isPanelHomeActive = !isMultiRoot && !activeFolderId;

  const panelRootId = layout?.defaultFavorItemId ?? panelFavorId;

  const navDropFolderIds = useMemo(() => {
    if (!layout) {
      return new Set<string>();
    }
    const extra: string[] = [];
    if (layout.showPanelHomeNav) {
      extra.push(panelRootId);
    }
    return collectNavFolderIds(layout.navEntries, extra);
  }, [layout, panelRootId]);

  const folderPickerRows = useMemo((): FavorFolderPickerRow[] => {
    if (!layout) {
      return [];
    }
    return flattenPanelNavToPickerRows(layout.navEntries, {
      includeHome: !isMultiRoot,
      homeTitle: layout.rootTitle || "全部",
      homeId: FAVOR_FOLDER_PICKER_HOME_ID
    });
  }, [isMultiRoot, layout]);

  const folderPickerValue = useMemo(
    () =>
      resolvePickerSelectionId({
        isMultiRoot,
        activeFolderId,
        panelFavorId
      }),
    [activeFolderId, isMultiRoot, panelFavorId]
  );

  const loadLayout = useCallback(async (showLoading: boolean) => {
    if (showLoading) {
      setLoading(true);
    }
    setLoadError("");
    try {
      const data = await clipApi.getPanelLayout();
      setLayout(data);
      return data;
    } catch (e) {
      setLayout(null);
      setLoadError(e instanceof Error ? e.message : String(e));
      return null;
    } finally {
      if (showLoading) {
        setLoading(false);
      }
    }
  }, []);

  const bootstrapOnce = useRef(false);

  useEffect(() => {
    if (bootstrapOnce.current) {
      return;
    }
    bootstrapOnce.current = true;

    void (async () => {
      const data = await loadLayout(true);
      if (!data) {
        return;
      }

      const params = new URLSearchParams(window.location.search);
      const existingFavorId = params.get("favorId");
      const existingFolderId = params.get("folderId");

      let initialFavorId = data.defaultFavorItemId;
      if (hostEmbed && existingFavorId) {
        initialFavorId = existingFavorId;
      } else if (data.mode === "multiRoot" && existingFavorId) {
        const validRoot = data.navEntries.some((e) => e.favorItemId === existingFavorId);
        if (validRoot) {
          initialFavorId = existingFavorId;
        }
      }

      const initialFolderId =
        existingFolderId && existingFolderId !== initialFavorId ? existingFolderId : null;

      setSelection({ favorId: initialFavorId, folderId: initialFolderId });
      setSelectionReady(true);

      setSearchParams(
        (prev) => {
          const next = new URLSearchParams(prev);
          if (initialFavorId) {
            next.set("favorId", initialFavorId);
          } else {
            next.delete("favorId");
          }
          if (hostEmbed) {
            next.set("embed", "1");
          }
          if (initialFolderId) {
            next.set("folderId", initialFolderId);
          } else {
            next.delete("folderId");
          }
          return next;
        },
        { replace: true }
      );
    })();
  }, [hostEmbed, loadLayout, setSearchParams]);

  const syncUrl = useCallback(
    (favorId: string, nextFolderId: string | null, options?: { replace?: boolean }) => {
      setSearchParams(
        (prev) => {
          const next = new URLSearchParams(prev);
          next.set("favorId", favorId);
          if (hostEmbed) {
            next.set("embed", "1");
          }
          if (nextFolderId && nextFolderId !== favorId) {
            next.set("folderId", nextFolderId);
          } else {
            next.delete("folderId");
          }
          return next;
        },
        { replace: options?.replace ?? false }
      );
    },
    [hostEmbed, setSearchParams]
  );

  const syncSelectionFromLocation = useCallback(() => {
    if (!layout) {
      return;
    }

    const params = new URLSearchParams(window.location.search);
    const urlFavorId = params.get("favorId");
    let nextFavorId = layout.defaultFavorItemId;

    if (hostEmbed && urlFavorId) {
      nextFavorId = urlFavorId;
    } else if (layout.mode === "multiRoot" && urlFavorId) {
      const validRoot = layout.navEntries.some((e) => e.favorItemId === urlFavorId);
      if (validRoot) {
        nextFavorId = urlFavorId;
      }
    } else if (urlFavorId) {
      nextFavorId = urlFavorId;
    }

    const urlFolderId = params.get("folderId");
    const nextFolderId = urlFolderId && urlFolderId !== nextFavorId ? urlFolderId : null;

    setSelection({ favorId: nextFavorId, folderId: nextFolderId });
    setSelectionReady(true);
  }, [hostEmbed, layout]);

  const navigate = useCallback(
    (nextPanelId: string, nextFolderId: string | null) => {
      if (!nextPanelId) {
        return;
      }
      const normalizedFolder =
        nextFolderId && nextFolderId !== nextPanelId ? nextFolderId : null;
      setSelection({ favorId: nextPanelId, folderId: normalizedFolder });
      syncUrl(nextPanelId, normalizedFolder);
    },
    [syncUrl]
  );

  const handleFolderChange = useCallback(
    (nextFolderId: string | null) => {
      if (!panelFavorId) {
        return;
      }
      setSelection({ favorId: panelFavorId, folderId: nextFolderId });
      syncUrl(panelFavorId, nextFolderId);
    },
    [panelFavorId, syncUrl]
  );

  const handleFolderPick = useCallback(
    (row: FavorFolderPickerRow) => {
      if (!layout) {
        return;
      }

      if (row.isHome || !row.id || row.id === FAVOR_FOLDER_PICKER_HOME_ID) {
        const homePanelId = panelFavorId || panelRootId;
        if (homePanelId) {
          navigate(homePanelId, null);
        }
        return;
      }

      if (isMultiRoot) {
        const rootId = resolvePanelRootForFolder(layout.navEntries, row.id);
        if (!rootId) {
          return;
        }
        if (rootId === row.id) {
          navigate(rootId, null);
        } else {
          navigate(rootId, row.id);
        }
        return;
      }

      const rootId = resolvePanelRootForFolder(layout.navEntries, row.id) ?? panelRootId;
      navigate(rootId, row.id);
    },
    [isMultiRoot, layout, navigate, panelFavorId, panelRootId]
  );

  const refreshNavStructure = useCallback(() => {
    void loadLayout(false);
  }, [loadLayout]);

  const patchNavEntries = useCallback((entries: PanelNavEntryDto[]) => {
    setLayout((prev) => (prev ? { ...prev, navEntries: entries } : prev));
  }, []);

  const handleMoveItemToNav = useCallback(
    async (itemId: string, targetFolderId: string) => {
      await clipApi.movePanelChild({ itemId, targetFolderId });
    },
    []
  );

  const togglePreferredNavVisible = useCallback(() => {
    setPreferredNavVisible((prev) => {
      const next = !prev;
      writeOverviewNavPreferredVisible(next);
      return next;
    });
  }, []);

  useEffect(() => {
    // Host navigation uses React Router pushes, which do not emit popstate.
    // Observe the router location for both host requests and back/forward so
    // local selection cannot keep showing the previous panel's folder.
    syncSelectionFromLocation();
  }, [searchParams, syncSelectionFromLocation]);

  const showNavChrome =
    preferredNavVisible && showOverviewNav && (layout != null || loading || Boolean(loadError));

  const panelMissing = Boolean(layout && !panelFavorId && !loading);
  const showFolderPickerChrome = folderPickerRows.length > 0;

  const renderPanelMainEmpty = (message: string, hint: string, busy = false): JSX.Element => (
    <div className="panel-page" aria-busy={busy || undefined}>
      <div className="panel-empty">
        <span>{message}</span>
        <span className="panel-empty-hint">{hint}</span>
      </div>
    </div>
  );

  return (
    <div
      ref={overviewRef}
      className={`panel-overview${showNavChrome ? "" : " panel-overview--nav-collapsed"}${itemDragActive ? " panel-overview--item-drag-to-nav" : ""}`}
    >
      {loadError ? <div className="panel-overview-sidebar-error panel-overview-global-error">{loadError}</div> : null}
      {showNavChrome ? (
        layout ? (
          <PanelOverviewSidebar
            layout={layout}
            navWidth={navWidth}
            isMultiRoot={isMultiRoot}
            panelRootId={panelRootId}
            activePanelId={panelFavorId}
            activeFolderId={activeFolderId}
            isPanelHomeActive={isPanelHomeActive}
            onNavigate={navigate}
            onOptimisticNavEntries={patchNavEntries}
            onNavStructureChanged={refreshNavStructure}
            externalDragOverNavId={itemDragOverNavId}
            externalItemDragActive={itemDragActive}
          />
        ) : (
          <aside
            className="panel-overview-sidebar panel-overview-sidebar--loading"
            aria-label="面板导航"
            aria-busy="true"
            style={{ width: navWidth, flexBasis: navWidth }}
          />
        )
      ) : null}
      {showNavChrome ? (
        <div
          className="panel-overview-splitter"
          role="separator"
          aria-orientation="vertical"
          aria-label="调整导航栏宽度"
          onPointerDown={onSplitterPointerDown}
        />
      ) : null}
      <section className="panel-overview-main" aria-label="面板内容">
        {showFolderPickerChrome || showOverviewNav ? (
          <div className="panel-toolbar panel-overview-chrome">
            {showFolderPickerChrome ? (
              <FavorFolderPickerPopup
                className="panel-toolbar-folder-picker"
                stretch
                rows={folderPickerRows}
                value={folderPickerValue}
                onSelect={handleFolderPick}
                ariaLabel="选择收藏夹"
              />
            ) : null}
            <button
              type="button"
              className={[
                "panel-overview-nav-toggle",
                preferredNavVisible ? "is-active" : "",
                !showOverviewNav ? "is-width-blocked" : ""
              ]
                .filter(Boolean)
                .join(" ")}
              aria-pressed={preferredNavVisible && showOverviewNav}
              title={
                !showOverviewNav
                  ? "窗口过窄，无法显示侧栏"
                  : preferredNavVisible
                    ? "隐藏侧栏"
                    : "显示侧栏"
              }
              disabled={!showOverviewNav}
              onClick={togglePreferredNavVisible}
            >
              侧栏
            </button>
          </div>
        ) : null}
        {panelFavorId ? (
          <PanelContent
            key={`${panelFavorId}:${activeFolderId ?? ""}`}
            favorId={panelFavorId}
            folderId={activeFolderId}
            hostEmbed={hostEmbed}
            onFolderChange={handleFolderChange}
            onNavStructureChanged={refreshNavStructure}
            navDropFolderIds={navDropFolderIds}
            onItemDragOverNav={setItemDragOverNavId}
            onItemDragActiveChange={setItemDragActive}
            onMoveItemToNav={handleMoveItemToNav}
          />
        ) : loading ? (
          renderPanelMainEmpty("正在加载面板…", "", true)
        ) : panelMissing || loadError ? (
          renderPanelMainEmpty(
            panelMissing ? "未找到超级面板" : "面板加载失败",
            panelMissing
              ? "请在收藏中创建顶层收藏夹。"
              : loadError || "请检查 ClipHost 是否已启动。"
          )
        ) : null}
      </section>
    </div>
  );
}
