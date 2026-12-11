import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { clipApi, type FavorEditRequest, type FavorItemDetailDto } from "../core/apiClient";
import { isComposingKeyboardEvent } from "../core/editableDom";
import { ClipPendingEditSessions } from "../core/clipPendingEditSessions";
import {
  parseSyntaxHighlightMode,
  useBodyEditorLanguageOnOpen,
  type ClipBodySyntaxHighlightMode
} from "../core/detectEditorLanguageFromText";
import { htmlToPlainText } from "../core/htmlToPlainText";
import {
  buildQqRichTextFromSegments,
  cloneImRichSegments,
  imRichSegmentsEqual,
  imRichSegmentsPlainSummary,
  normalizeImRichOrigin
} from "../core/imRichTypes";
import type { ImRichSegmentDto } from "../core/apiClient";
import { stripInternalFavoriteMarker } from "./favoritesItemUtils";
import {
  filePathsEqual,
  supportsBodyEditing,
  supportsHtmlTabs,
  supportsImTab,
  supportsQqTab,
  type EditorTab,
  type HtmlEditSurface
} from "./clipLikeEditorShared";
import { ImRichEditorPanel } from "./ImRichEditorPanel";
import { PanZoomImageViewer } from "./PanZoomImageViewer";
import { ClipItemFilePathListEditor } from "./ClipItemFilePathListEditor";
import { StepPresentationPreview } from "./StepPresentationPreview";

const ClipItemCodeMirrorEditor = lazy(async () => {
  const mod = await import("./ClipItemCodeMirrorEditor");
  return { default: mod.ClipItemCodeMirrorEditor };
});

const ClipItemHtmlRichEditor = lazy(async () => {
  const mod = await import("./ClipItemHtmlRichEditor");
  return { default: mod.ClipItemHtmlRichEditor };
});

const codemirrorFallback = <div className="clip-item-editor-codemirror-fallback" aria-hidden="true" />;

type DraftSnapshot = {
  readonly draftTitle: string;
  readonly draftBody: string;
  readonly draftHtml: string;
  readonly draftQq: string;
  readonly draftImSegments: readonly ImRichSegmentDto[];
  readonly draftFilePaths: readonly string[];
  readonly draftExecuteParam: string;
  readonly draftStepData: string;
  readonly draftCommand: string;
  readonly draftLinkUrl: string;
  readonly draftLinkTitle: string;
};

function applyDetailToDrafts(
  d: FavorItemDetailDto,
  setters: {
    setDraftTitle: (v: string) => void;
    setDraftBody: (v: string) => void;
    setDraftHtml: (v: string) => void;
    setDraftQq: (v: string) => void;
    setDraftImSegments: (v: ImRichSegmentDto[]) => void;
    setDraftFilePaths: (v: string[]) => void;
    setDraftExecuteParam: (v: string) => void;
    setDraftStepData: (v: string) => void;
    setDraftCommand: (v: string) => void;
    setDraftLinkUrl: (v: string) => void;
    setDraftLinkTitle: (v: string) => void;
  }
): void {
  setters.setDraftTitle(stripInternalFavoriteMarker(d.title ?? ""));
  setters.setDraftBody(d.bodyText ?? "");
  setters.setDraftHtml(d.htmlData ?? "");
  setters.setDraftQq(d.qqRichText ?? "");
  setters.setDraftImSegments(cloneImRichSegments(d.imRichSegments ?? []));
  setters.setDraftFilePaths([...(d.filePaths ?? [])]);
  setters.setDraftExecuteParam(d.executeParam ?? "");
  setters.setDraftStepData(d.stepData ?? "");
  setters.setDraftCommand(d.command ?? "");
  setters.setDraftLinkUrl(d.linkUrl ?? "");
  setters.setDraftLinkTitle(d.linkTitle ?? "");
}

function defaultEditorTab(kind: string): EditorTab {
  if (supportsImTab(kind)) {
    return "im";
  }
  if (supportsHtmlTabs(kind)) {
    return "html";
  }
  return "text";
}

function buildFavoritePatch(
  detail: FavorItemDetailDto,
  drafts: DraftSnapshot
): FavorEditRequest | null {
  const patch: FavorEditRequest = {};
  const origTitle = stripInternalFavoriteMarker(detail.title ?? "");
  if (drafts.draftTitle !== origTitle) {
    patch.title = drafts.draftTitle;
  }

  const htmlChanged =
    supportsHtmlTabs(detail.kind) && drafts.draftHtml !== (detail.htmlData ?? "");
  if (htmlChanged) {
    patch.htmlData = drafts.draftHtml;
    const nextBodyFromHtml = htmlToPlainText(drafts.draftHtml);
    if (nextBodyFromHtml !== (detail.bodyText ?? "")) {
      patch.bodyText = nextBodyFromHtml;
    }
  } else if (supportsBodyEditing(detail.kind) && !supportsImTab(detail.kind) && drafts.draftBody !== (detail.bodyText ?? "")) {
    patch.bodyText = drafts.draftBody;
    if (supportsHtmlTabs(detail.kind)) {
      patch.htmlData = "";
      patch.htmlSourceUrl = "";
    }
  }

  if (supportsImTab(detail.kind)) {
    const originalSegments = detail.imRichSegments ?? [];
    if (!imRichSegmentsEqual(drafts.draftImSegments, originalSegments)) {
      const origin = normalizeImRichOrigin(detail.imRichOrigin);
      patch.qqRichText = buildQqRichTextFromSegments(drafts.draftImSegments, origin);
      const nextSummary = imRichSegmentsPlainSummary(drafts.draftImSegments);
      if (nextSummary !== (detail.bodyText ?? "")) {
        patch.bodyText = nextSummary;
      }
    }
  } else if (supportsQqTab(detail.kind) && drafts.draftQq !== (detail.qqRichText ?? "")) {
    patch.qqRichText = drafts.draftQq;
  }

  if (detail.kind === "FileClipItem") {
    const normalizePaths = (list: readonly string[]): string[] =>
      list.map((p) => p.trim()).filter((p) => p.length > 0);
    const original = normalizePaths(detail.filePaths ?? []);
    const next = normalizePaths(drafts.draftFilePaths);
    if (!filePathsEqual(original, next)) {
      patch.filePaths = next;
    }
  }

  if (detail.kind === "ActionClipItem" && drafts.draftExecuteParam !== (detail.executeParam ?? "")) {
    patch.executeParam = drafts.draftExecuteParam;
  }

  if (detail.kind === "StepClipItem" && drafts.draftStepData !== (detail.stepData ?? "")) {
    patch.stepData = drafts.draftStepData;
  }

  if (detail.kind === "CmdClipItem" && drafts.draftCommand !== (detail.command ?? "")) {
    patch.command = drafts.draftCommand;
  }

  if (detail.kind === "LinkClipItem") {
    if (drafts.draftLinkUrl !== (detail.linkUrl ?? "")) {
      patch.linkUrl = drafts.draftLinkUrl;
    }
    if (drafts.draftLinkTitle !== (detail.linkTitle ?? "")) {
      patch.linkTitle = drafts.draftLinkTitle;
    }
  }

  if (Object.keys(patch).length === 0) {
    return null;
  }
  if (detail.revision) {
    patch.expectedRevision = detail.revision;
  }
  return patch;
}

function mergeDetailAfterPreviewSave(detail: FavorItemDetailDto, patch: FavorEditRequest): FavorItemDetailDto {
  return {
    ...detail,
    title: patch.title ?? detail.title,
    bodyText: patch.bodyText ?? detail.bodyText,
    htmlData: patch.htmlData ?? detail.htmlData,
    htmlSourceUrl: patch.htmlSourceUrl ?? detail.htmlSourceUrl,
    qqRichText: patch.qqRichText ?? detail.qqRichText,
    filePaths: patch.filePaths ?? detail.filePaths,
    executeParam: patch.executeParam ?? detail.executeParam,
    stepData: patch.stepData ?? detail.stepData,
    command: patch.command ?? detail.command,
    linkUrl: patch.linkUrl ?? detail.linkUrl,
    linkTitle: patch.linkTitle ?? detail.linkTitle,
    updateTime: new Date().toISOString()
  };
}

export type FavoriteItemEditorPanelProps = {
  itemId?: string | null;
  previewDetail?: FavorItemDetailDto | null;
  onPreviewDetailChange?: (detail: FavorItemDetailDto) => void;
  onClose: () => void;
  onSaved?: () => void;
  persistAfterSave?: boolean;
  enableEscapeClose?: boolean;
  previewMode?: boolean;
};

export function FavoriteItemEditorPanel(props: FavoriteItemEditorPanelProps): JSX.Element {
  const {
    itemId,
    previewDetail,
    onPreviewDetailChange,
    onClose,
    onSaved,
    persistAfterSave = false,
    enableEscapeClose = false,
    previewMode = false
  } = props;

  const activeKey = previewMode ? previewDetail?.id ?? "" : itemId ?? "";
  const [detail, setDetail] = useState<FavorItemDetailDto | null>(previewDetail ?? null);
  const [loadError, setLoadError] = useState("");
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState("");
  const [propsOpen, setPropsOpen] = useState(false);
  const [tab, setTab] = useState<EditorTab>("text");
  const [htmlEditSurface, setHtmlEditSurface] = useState<HtmlEditSurface>("rich");

  const [draftTitle, setDraftTitle] = useState("");
  const [draftBody, setDraftBody] = useState("");
  const [draftHtml, setDraftHtml] = useState("");
  const [draftQq, setDraftQq] = useState("");
  const [draftImSegments, setDraftImSegments] = useState<ImRichSegmentDto[]>([]);
  const [draftFilePaths, setDraftFilePaths] = useState<string[]>([]);
  const [draftExecuteParam, setDraftExecuteParam] = useState("");
  const [draftStepData, setDraftStepData] = useState("");
  const [draftCommand, setDraftCommand] = useState("");
  const [draftLinkUrl, setDraftLinkUrl] = useState("");
  const [draftLinkTitle, setDraftLinkTitle] = useState("");
  const [textBodySyntaxMode, setTextBodySyntaxMode] = useState<ClipBodySyntaxHighlightMode>("auto");

  const autoTextBodyEditorLanguage = useBodyEditorLanguageOnOpen(
    draftBody,
    activeKey,
    detail !== null && detail.id === activeKey
  );

  const textBodyEditorLanguage = useMemo(
    () => (textBodySyntaxMode === "auto" ? autoTextBodyEditorLanguage : textBodySyntaxMode),
    [textBodySyntaxMode, autoTextBodyEditorLanguage]
  );

  const draftsSnapshot = useMemo(
    (): DraftSnapshot => ({
      draftTitle,
      draftBody,
      draftHtml,
      draftQq,
      draftImSegments,
      draftFilePaths,
      draftExecuteParam,
      draftStepData,
      draftCommand,
      draftLinkUrl,
      draftLinkTitle
    }),
    [
      draftTitle,
      draftBody,
      draftHtml,
      draftQq,
      draftImSegments,
      draftFilePaths,
      draftExecuteParam,
      draftStepData,
      draftCommand,
      draftLinkUrl,
      draftLinkTitle
    ]
  );

  const detailRef = useRef(detail);
  const draftsRef = useRef(draftsSnapshot);
  const activeKeyRef = useRef(activeKey);
  const previewDocument = previewMode ? previewDetail : null;
  const editorLifetimeRef = useRef({ activeKey, previewMode, previewDocument });
  const mountedRef = useRef(true);
  const activeSaveRef = useRef<object | null>(null);
  const saveRequestSeqRef = useRef(0);
  const appliedSaveSeqRef = useRef(0);
  detailRef.current = detail;
  draftsRef.current = draftsSnapshot;
  activeKeyRef.current = activeKey;
  if (editorLifetimeRef.current.activeKey !== activeKey
      || editorLifetimeRef.current.previewMode !== previewMode
      || editorLifetimeRef.current.previewDocument !== previewDocument) {
    editorLifetimeRef.current = { activeKey, previewMode, previewDocument };
  }

  // A favorite editor owns a separate pending favor ID; the process-wide list session has
  // no draft lifetime. Preview documents never create an owner in the host.
  const editSessionsRef = useRef<ClipPendingEditSessions | null>(null);
  if (editSessionsRef.current === null) {
    editSessionsRef.current = new ClipPendingEditSessions(
      async (id) => (await clipApi.createFavorEditWebSession(id)).sessionId,
      (sessionId) => clipApi.deleteWebSession(sessionId)
    );
  }
  const openedIdsRef = useRef(new Set<string>());
  const pendingWritesRef = useRef(new Map<string, Promise<FavorItemDetailDto>>());
  const successfulWritesRef = useRef(new Map<string, Promise<FavorItemDetailDto>>());
  const uncertainWritesRef = useRef(new Set<string>());
  const activeLoadsRef = useRef(new Map<string, number>());
  const detailSessionTokenRef = useRef<string | null>(null);

  const beginEditSession = useCallback(async (id: string): Promise<string> => {
    const token = await editSessionsRef.current!.begin(id);
    openedIdsRef.current.add(id);
    return token;
  }, []);

  const endEditSession = useCallback(async (id: string): Promise<void> => {
    await editSessionsRef.current!.end(
      id,
      async () => {
        let write = pendingWritesRef.current.get(id);
        while (write) {
          await write;
          const next = pendingWritesRef.current.get(id);
          if (next === write) break;
          write = next;
        }
      },
      () => (activeLoadsRef.current.get(id) ?? 0) === 0
        && !uncertainWritesRef.current.has(id)
    );
    if (!editSessionsRef.current!.has(id)) {
      openedIdsRef.current.delete(id);
      pendingWritesRef.current.delete(id);
      successfulWritesRef.current.delete(id);
    }
  }, []);

  const persistFavoriteDraft = useCallback((
    original: FavorItemDetailDto,
    drafts: DraftSnapshot
  ): Promise<FavorItemDetailDto> => {
    const prior = pendingWritesRef.current.get(original.id);
    let submittedWrite = false;
    const request = (async (): Promise<FavorItemDetailDto> => {
      const base = prior ? await prior : original;
      const patch = buildFavoritePatch(base, drafts);
      if (!patch) return base;
      submittedWrite = true;
      return clipApi.updateFavorite(base.id, patch);
    })();
    pendingWritesRef.current.set(original.id, request);
    void request.then(
      () => {
        successfulWritesRef.current.set(original.id, request);
        if (submittedWrite) uncertainWritesRef.current.delete(original.id);
      },
      (error) => {
        // The host confirmed that a WRITE_CONFLICT did not commit. Keep the draft,
        // but let the editor release its pending owner when the user closes it.
        if ((error as Error & { code?: string })?.code !== "WRITE_CONFLICT")
          uncertainWritesRef.current.add(original.id);
        if (pendingWritesRef.current.get(original.id) === request) {
          const successful = successfulWritesRef.current.get(original.id);
          if (successful) pendingWritesRef.current.set(original.id, successful);
          else pendingWritesRef.current.delete(original.id);
        }
      }
    );
    return request;
  }, []);

  useEffect(() => {
    activeSaveRef.current = null;
    setSaving(false);
    if (previewMode) {
      detailSessionTokenRef.current = null;
      for (const id of [...openedIdsRef.current])
        void endEditSession(id).catch(() => undefined);
      if (!previewDetail) {
        setDetail(null);
        return;
      }
      setDetail(previewDetail);
      applyDetailToDrafts(previewDetail, {
        setDraftTitle,
        setDraftBody,
        setDraftHtml,
        setDraftQq,
        setDraftImSegments,
        setDraftFilePaths,
        setDraftExecuteParam,
        setDraftStepData,
        setDraftCommand,
        setDraftLinkUrl,
        setDraftLinkTitle
      });
      setTab(defaultEditorTab(previewDetail.kind));
      setPropsOpen(false);
      setLoadError("");
      setSaveError("");
      return;
    }

    if (!itemId) {
      detailSessionTokenRef.current = null;
      setDetail(null);
      for (const id of [...openedIdsRef.current])
        void endEditSession(id).catch(() => undefined);
      return;
    }

    let cancelled = false;
    let activeLoad = true;
    activeLoadsRef.current.set(itemId, (activeLoadsRef.current.get(itemId) ?? 0) + 1);
    const deactivateLoad = (): void => {
      if (!activeLoad) return;
      activeLoad = false;
      const remaining = (activeLoadsRef.current.get(itemId) ?? 1) - 1;
      if (remaining > 0) activeLoadsRef.current.set(itemId, remaining);
      else activeLoadsRef.current.delete(itemId);
    };
    const releaseIfUnused = (): void => {
      if ((activeLoadsRef.current.get(itemId) ?? 0) === 0)
        void endEditSession(itemId).catch(() => undefined);
    };
    const run = async (): Promise<void> => {
      setLoadError("");
      setSaveError("");
      try {
        // Register before exposing a draft or reading the item from the host cache.
        const token = await beginEditSession(itemId);
        if (cancelled) {
          releaseIfUnused();
          return;
        }
        const previous = detailRef.current;
        if (previous?.id === itemId && detailSessionTokenRef.current === token) {
          // A → B → A reuses the still-active owner and its unsaved draft.
          return;
        }
        if (previous && previous.id !== itemId) {
          // Selection changes discard the old unsaved draft, as before. A write already
          // submitted for that row must settle before its owner can be released.
          await endEditSession(previous.id).catch(() => undefined);
        }
        if (cancelled) {
          releaseIfUnused();
          return;
        }
        const d = await clipApi.getFavorite(itemId);
        if (cancelled || d.id !== itemId) {
          if (cancelled) releaseIfUnused();
          else {
            deactivateLoad();
            void endEditSession(itemId).catch(() => undefined);
          }
          return;
        }
        setDetail(d);
        detailSessionTokenRef.current = token;
        applyDetailToDrafts(d, {
          setDraftTitle,
          setDraftBody,
          setDraftHtml,
          setDraftQq,
          setDraftImSegments,
          setDraftFilePaths,
          setDraftExecuteParam,
          setDraftStepData,
          setDraftCommand,
          setDraftLinkUrl,
          setDraftLinkTitle
        });
        setTab(defaultEditorTab(d.kind));
        setPropsOpen(false);
      } catch (err) {
        if (!cancelled) {
          setLoadError((err as Error).message);
          setDetail(null);
          deactivateLoad();
          const previous = detailRef.current;
          if (previous && previous.id !== itemId)
            void endEditSession(previous.id).catch(() => undefined);
        }
        if (cancelled) releaseIfUnused();
        else
          void endEditSession(itemId).catch(() => undefined);
      }
    };
    void run();
    return () => {
      cancelled = true;
      deactivateLoad();
    };
  }, [itemId, previewDetail, previewMode, beginEditSession, endEditSession]);

  const unmountCloseTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(() => {
    mountedRef.current = true;
    // StrictMode rehearses an effect cleanup without unmounting the editor. Close only
    // after the next task confirms this document did not mount again.
    if (unmountCloseTimerRef.current !== null) {
      clearTimeout(unmountCloseTimerRef.current);
      unmountCloseTimerRef.current = null;
    }
    return () => {
      mountedRef.current = false;
      unmountCloseTimerRef.current = setTimeout(() => {
        unmountCloseTimerRef.current = null;
        for (const id of [...openedIdsRef.current])
          void endEditSession(id).catch(() => undefined);
      }, 0);
    };
  }, [endEditSession]);

  useEffect(() => {
    setHtmlEditSurface("rich");
    setTextBodySyntaxMode("auto");
  }, [activeKey]);

  const persistDrafts = useCallback(
    async (closeAfter: boolean): Promise<void> => {
      if (!mountedRef.current) return;
      const d = detail;
      if (!d || d.id !== activeKey) {
        if (closeAfter) {
          onClose();
        }
        return;
      }

      const patch = buildFavoritePatch(d, draftsSnapshot);
      if (!patch && (previewMode || !pendingWritesRef.current.has(d.id))) {
        if (closeAfter) {
          onClose();
        }
        return;
      }

      const lifetime = editorLifetimeRef.current;
      const request = { sequence: ++saveRequestSeqRef.current };
      activeSaveRef.current = request;
      const ownsUi = (): boolean => mountedRef.current
        && editorLifetimeRef.current === lifetime
        && activeSaveRef.current === request;
      try {
        setSaving(true);
        setSaveError("");
        if (previewMode) {
          const next = mergeDetailAfterPreviewSave(d, patch!);
          detailRef.current = next;
          setDetail(next);
          onPreviewDetailChange?.(next);
          onSaved?.();
          if (!persistAfterSave && closeAfter) {
            onClose();
          }
          return;
        }

        const dto = await persistFavoriteDraft(d, draftsSnapshot);
        if (mountedRef.current && editorLifetimeRef.current === lifetime
            && activeKeyRef.current === d.id && request.sequence >= appliedSaveSeqRef.current) {
          appliedSaveSeqRef.current = request.sequence;
          detailRef.current = dto;
          setDetail(dto);
          if (ownsUi() && draftsRef.current === draftsSnapshot) {
            applyDetailToDrafts(dto, {
              setDraftTitle,
              setDraftBody,
              setDraftHtml,
              setDraftQq,
              setDraftImSegments,
              setDraftFilePaths,
              setDraftExecuteParam,
              setDraftStepData,
              setDraftCommand,
              setDraftLinkUrl,
              setDraftLinkTitle
            });
          }
        }
        onSaved?.();
        if (ownsUi() && draftsRef.current === draftsSnapshot
            && closeAfter && (!persistAfterSave || !patch)) {
          onClose();
        }
      } catch (err) {
        if (ownsUi()) setSaveError((err as Error).message);
      } finally {
        if (ownsUi()) {
          activeSaveRef.current = null;
          setSaving(false);
        }
      }
    },
    [
      activeKey,
      detail,
      draftsSnapshot,
      onClose,
      onPreviewDetailChange,
      onSaved,
      persistAfterSave,
      persistFavoriteDraft,
      previewMode
    ]
  );

  useEffect(() => {
    if (!enableEscapeClose) {
      return;
    }
    const onKey = (event: globalThis.KeyboardEvent): void => {
      if (event.key === "Escape" && !isComposingKeyboardEvent(event)) {
        void persistDrafts(true);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
    };
  }, [enableEscapeClose, persistDrafts]);

  const surfaceInSync = detail !== null && detail.id === activeKey;
  const kind = detail?.kind ?? "";
  const showTextTabs = supportsHtmlTabs(kind);
  const showImTab = supportsImTab(kind);
  const showQqTab = supportsQqTab(kind);
  const showBody = supportsBodyEditing(kind);
  const showTextBodySyntaxInFooter = surfaceInSync && showBody && ((!showTextTabs && !showImTab) || tab === "text");
  const isFolder = detail?.isFolder ?? false;

  return (
    <div className="clip-item-editor-panel-root">
      <div className="clip-item-editor-head">
        <h2 id="favorite-item-editor-title" className="clip-item-editor-title">
          {previewMode ? "收藏编辑器预览" : "编辑收藏"}
        </h2>
        <div className="clip-item-editor-head-actions">
          <button
            type="button"
            className="clip-item-editor-linklike"
            onClick={() => setPropsOpen((v) => !v)}
            aria-expanded={propsOpen}
            disabled={!surfaceInSync}
          >
            属性
          </button>
          <button
            type="button"
            className="clip-item-editor-close"
            onClick={() => void persistDrafts(true)}
            aria-label="关闭"
          >
            ×
          </button>
        </div>
      </div>

      {loadError ? <p className="clip-item-editor-error">{loadError}</p> : null}
      {detail === null && !loadError ? <div className="clip-item-editor-body-busy" aria-busy="true" /> : null}

      {detail ? (
        <div className="clip-item-editor-body-zone">
          {!surfaceInSync && !loadError ? (
            <div
              className="clip-item-editor-sync-mask"
              role="status"
              aria-live="polite"
              aria-label="正在同步所选条目"
            />
          ) : null}

          <div className="clip-item-editor-form-chrome">
            <label className="clip-item-editor-field clip-item-editor-title-field">
              <span className="clip-item-editor-label">标题</span>
              <input
                type="text"
                className="clip-item-editor-input"
                value={draftTitle}
                onChange={(e) => setDraftTitle(e.target.value)}
                placeholder="可选"
                disabled={!surfaceInSync || saving}
              />
            </label>

            {showBody && showImTab ? (
              <div className="clip-item-editor-tabs" role="tablist" aria-label="内容分区">
                <button
                  type="button"
                  role="tab"
                  aria-selected={tab === "im"}
                  className={tab === "im" ? "clip-item-editor-tab is-active" : "clip-item-editor-tab"}
                  onClick={() => setTab("im")}
                  disabled={!surfaceInSync}
                >
                  图文
                </button>
                {showQqTab ? (
                  <button
                    type="button"
                    role="tab"
                    aria-selected={tab === "qq"}
                    className={tab === "qq" ? "clip-item-editor-tab is-active" : "clip-item-editor-tab"}
                    onClick={() => setTab("qq")}
                    disabled={!surfaceInSync}
                  >
                    XML 源码
                  </button>
                ) : null}
              </div>
            ) : null}

            {showBody && showTextTabs ? (
              <div className="clip-item-editor-tabs" role="tablist" aria-label="内容分区">
                <button
                  type="button"
                  role="tab"
                  aria-selected={tab === "text"}
                  className={tab === "text" ? "clip-item-editor-tab is-active" : "clip-item-editor-tab"}
                  onClick={() => setTab("text")}
                  disabled={!surfaceInSync}
                >
                  文本
                </button>
                <button
                  type="button"
                  role="tab"
                  aria-selected={tab === "html"}
                  className={tab === "html" ? "clip-item-editor-tab is-active" : "clip-item-editor-tab"}
                  onClick={() => setTab("html")}
                  disabled={!surfaceInSync}
                >
                  HTML
                </button>
                {showQqTab ? (
                  <button
                    type="button"
                    role="tab"
                    aria-selected={tab === "qq"}
                    className={tab === "qq" ? "clip-item-editor-tab is-active" : "clip-item-editor-tab"}
                    onClick={() => setTab("qq")}
                    disabled={!surfaceInSync}
                  >
                    QQ富文本
                  </button>
                ) : null}
              </div>
            ) : null}
          </div>

          {isFolder ? (
            <div className="clip-item-editor-readonly">
              <p className="clip-item-editor-muted">收藏夹仅支持修改标题。</p>
            </div>
          ) : null}

          {showBody && showImTab && tab === "im" ? (
            <ImRichEditorPanel
              origin={normalizeImRichOrigin(detail.imRichOrigin)}
              segments={draftImSegments}
              onChange={setDraftImSegments}
              disabled={!surfaceInSync || saving}
            />
          ) : null}

          {kind === "ImageClipItem" ? (
            <div className="clip-item-editor-media">
              {!previewMode ? (
                <PanZoomImageViewer
                  key={detail.id}
                  src={clipApi.favoriteImageUrl(detail.id)}
                  alt=""
                  toolbarAriaLabel="图片预览"
                />
              ) : (
                <div className="clip-item-editor-muted favorite-editor-dev-image-placeholder">
                  预览模式：无真实图片数据
                </div>
              )}
              <p className="clip-item-editor-muted">图片收藏仅支持修改标题；像素内容请在桌面端处理。</p>
            </div>
          ) : null}

          {kind === "FileClipItem" ? (
            <div className="clip-item-editor-files">
              <ClipItemFilePathListEditor
                documentKey={detail.id}
                paths={draftFilePaths}
                onChange={setDraftFilePaths}
                disabled={!surfaceInSync || saving}
                idPrefix="favorite-editor-fp"
              />
            </div>
          ) : null}

          {kind === "ActionClipItem" ? (
            <div className="clip-item-editor-field favorite-editor-action-block">
              <div className="clip-item-editor-prop-row">
                <span className="clip-item-editor-prop-k">动作</span>
                <span className="clip-item-editor-prop-v">
                  {detail.actionTitle || detail.actionId || "—"}
                </span>
              </div>
              {detail.actionId ? (
                <div className="clip-item-editor-prop-row">
                  <span className="clip-item-editor-prop-k">ID</span>
                  <span className="clip-item-editor-prop-v clip-item-editor-prop-mono">{detail.actionId}</span>
                </div>
              ) : null}
              <label className="clip-item-editor-field clip-item-editor-field-grow">
                <span className="clip-item-editor-label">运行参数</span>
                <textarea
                  className="clip-item-editor-textarea clip-item-editor-textarea-mono"
                  rows={6}
                  value={draftExecuteParam}
                  onChange={(e) => setDraftExecuteParam(e.target.value)}
                  placeholder="每行一个输入参数，格式与 Quicker 动作输入一致"
                  disabled={!surfaceInSync || saving}
                  spellCheck={false}
                  autoComplete="off"
                  autoCorrect="off"
                  autoCapitalize="off"
                  data-gramm="false"
                  data-enable-grammarly="false"
                />
              </label>
            </div>
          ) : null}

          {kind === "StepClipItem" ? (
            <div className="clip-item-editor-field clip-item-editor-field-grow">
              <StepPresentationPreview
                stepData={draftStepData}
                initialPresentation={detail.stepPresentation ?? null}
              />
              <span className="clip-item-editor-label">步骤数据</span>
              <Suspense fallback={codemirrorFallback}>
                <ClipItemCodeMirrorEditor
                  documentKey={detail.id}
                  value={draftStepData}
                  onChange={setDraftStepData}
                  language="plaintext"
                  mono
                />
              </Suspense>
            </div>
          ) : null}

          {kind === "CmdClipItem" ? (
            <div className="clip-item-editor-field clip-item-editor-field-grow">
              <span className="clip-item-editor-label">命令</span>
              <Suspense fallback={codemirrorFallback}>
                <ClipItemCodeMirrorEditor
                  documentKey={detail.id}
                  value={draftCommand}
                  onChange={setDraftCommand}
                  language="plaintext"
                  mono
                />
              </Suspense>
            </div>
          ) : null}

          {kind === "LinkClipItem" ? (
            <div className="favorite-editor-link-fields">
              <label className="clip-item-editor-field">
                <span className="clip-item-editor-label">链接标题</span>
                <input
                  type="text"
                  className="clip-item-editor-input"
                  value={draftLinkTitle}
                  onChange={(e) => setDraftLinkTitle(e.target.value)}
                  disabled={!surfaceInSync || saving}
                />
              </label>
              <label className="clip-item-editor-field">
                <span className="clip-item-editor-label">URL</span>
                <input
                  type="url"
                  className="clip-item-editor-input"
                  value={draftLinkUrl}
                  onChange={(e) => setDraftLinkUrl(e.target.value)}
                  placeholder="https://"
                  disabled={!surfaceInSync || saving}
                />
              </label>
            </div>
          ) : null}

          {showBody && !showTextTabs && !showImTab ? (
            <div className="clip-item-editor-field clip-item-editor-field-grow" role="group" aria-label="内容">
              <span className="clip-item-editor-label">内容</span>
              <Suspense fallback={codemirrorFallback}>
                <ClipItemCodeMirrorEditor
                  documentKey={detail.id}
                  value={draftBody}
                  onChange={setDraftBody}
                  language={textBodyEditorLanguage}
                />
              </Suspense>
            </div>
          ) : null}

          {showBody && showTextTabs && tab === "text" ? (
            <div className="clip-item-editor-field clip-item-editor-field-grow" role="group" aria-label="文本">
              <Suspense fallback={codemirrorFallback}>
                <ClipItemCodeMirrorEditor
                  documentKey={detail.id}
                  value={draftBody}
                  onChange={setDraftBody}
                  language={textBodyEditorLanguage}
                />
              </Suspense>
            </div>
          ) : null}

          {showBody && showTextTabs && tab === "html" ? (
            <div className="clip-item-editor-field clip-item-editor-field-grow clip-item-editor-html-tab">
              <div className="clip-item-editor-html-tab-head">
                {htmlEditSurface === "rich" ? (
                  <p className="clip-item-editor-html-mode-hint clip-item-editor-muted">
                    可视化适合日常排版；整页或复杂 HTML 请切换到「源码」以免被规范化裁剪。
                  </p>
                ) : null}
                <div className="clip-item-editor-html-surface-tabs" role="tablist" aria-label="HTML 编辑方式">
                  <button
                    type="button"
                    role="tab"
                    aria-selected={htmlEditSurface === "rich"}
                    className={
                      htmlEditSurface === "rich"
                        ? "clip-item-editor-html-surface-tab is-active"
                        : "clip-item-editor-html-surface-tab"
                    }
                    onClick={() => setHtmlEditSurface("rich")}
                    disabled={!surfaceInSync}
                  >
                    可视化
                  </button>
                  <button
                    type="button"
                    role="tab"
                    aria-selected={htmlEditSurface === "source"}
                    className={
                      htmlEditSurface === "source"
                        ? "clip-item-editor-html-surface-tab is-active"
                        : "clip-item-editor-html-surface-tab"
                    }
                    onClick={() => setHtmlEditSurface("source")}
                    disabled={!surfaceInSync}
                  >
                    源码
                  </button>
                </div>
              </div>
              {detail.htmlSourceUrl ? (
                <div className="clip-item-editor-html-source" role="group" aria-label="来源页面链接">
                  <span className="clip-item-editor-html-source-title">来源页面</span>
                  <a
                    className="clip-item-editor-html-source-link"
                    href={detail.htmlSourceUrl}
                    target="_blank"
                    rel="noreferrer"
                    title={detail.htmlSourceUrl}
                  >
                    {detail.htmlSourceUrl}
                  </a>
                </div>
              ) : null}
              {htmlEditSurface === "rich" ? (
                <Suspense fallback={codemirrorFallback}>
                  <ClipItemHtmlRichEditor
                    documentKey={detail.id}
                    value={draftHtml}
                    onChange={setDraftHtml}
                    disabled={!surfaceInSync}
                  />
                </Suspense>
              ) : (
                <Suspense fallback={codemirrorFallback}>
                  <ClipItemCodeMirrorEditor
                    documentKey={detail.id}
                    value={draftHtml}
                    onChange={setDraftHtml}
                    language="html"
                    mono
                  />
                </Suspense>
              )}
            </div>
          ) : null}

          {showBody && showImTab && tab === "qq" ? (
            <div className="clip-item-editor-field clip-item-editor-field-grow" role="group" aria-label="QQ富文本">
              <span className="clip-item-editor-label">QQ富文本</span>
              <Suspense fallback={codemirrorFallback}>
                <ClipItemCodeMirrorEditor
                  documentKey={detail.id}
                  value={draftQq}
                  onChange={setDraftQq}
                  language="plaintext"
                  mono
                />
              </Suspense>
            </div>
          ) : null}

          {showBody && showTextTabs && showQqTab && tab === "qq" ? (
            <div className="clip-item-editor-field clip-item-editor-field-grow" role="group" aria-label="QQ富文本">
              <span className="clip-item-editor-label">QQ富文本</span>
              <Suspense fallback={codemirrorFallback}>
                <ClipItemCodeMirrorEditor
                  documentKey={detail.id}
                  value={draftQq}
                  onChange={setDraftQq}
                  language="plaintext"
                  mono
                />
              </Suspense>
            </div>
          ) : null}

          {!showBody &&
          !isFolder &&
          kind !== "ImageClipItem" &&
          kind !== "FileClipItem" &&
          kind !== "ActionClipItem" &&
          kind !== "StepClipItem" &&
          kind !== "CmdClipItem" &&
          kind !== "LinkClipItem" ? (
            <div className="clip-item-editor-readonly">
              <p className="clip-item-editor-muted">此类型当前仅支持修改标题；完整数据见下方 JSON。</p>
              <pre className="clip-item-editor-json">{detail.rawJson}</pre>
            </div>
          ) : null}

          {propsOpen ? (
            <aside className="clip-item-editor-props" aria-label="属性">
              <div className="clip-item-editor-prop-row">
                <span className="clip-item-editor-prop-k">ID</span>
                <span className="clip-item-editor-prop-v">{detail.id}</span>
              </div>
              <div className="clip-item-editor-prop-row">
                <span className="clip-item-editor-prop-k">类型</span>
                <span className="clip-item-editor-prop-v">{detail.kind}</span>
              </div>
              <div className="clip-item-editor-prop-row">
                <span className="clip-item-editor-prop-k">创建</span>
                <span className="clip-item-editor-prop-v">{detail.createTime}</span>
              </div>
              <div className="clip-item-editor-prop-row">
                <span className="clip-item-editor-prop-k">更新</span>
                <span className="clip-item-editor-prop-v">{detail.updateTime}</span>
              </div>
            </aside>
          ) : null}

          {saveError ? <p className="clip-item-editor-error">{saveError}</p> : null}

          <div className="clip-item-editor-footer">
            <div className="clip-item-editor-footer-lead">
              {showTextBodySyntaxInFooter ? (
                <label className="clip-item-editor-footer-syntax">
                  <span className="clip-item-editor-footer-syntax-label">语法高亮</span>
                  <select
                    className="clip-item-editor-syntax-select clip-item-editor-input"
                    value={textBodySyntaxMode}
                    onChange={(e) => {
                      setTextBodySyntaxMode(parseSyntaxHighlightMode(e.target.value));
                    }}
                    disabled={!surfaceInSync}
                    aria-label="语法高亮"
                  >
                    <option value="auto">自动</option>
                    <option value="plaintext">纯文本</option>
                    <option value="html">HTML</option>
                    <option value="css">CSS</option>
                    <option value="javascript">JavaScript</option>
                    <option value="json">JSON</option>
                    <option value="csharp">C#</option>
                  </select>
                </label>
              ) : null}
            </div>
            <div className="clip-item-editor-footer-actions">
              <button type="button" className="clip-item-editor-btn" onClick={onClose} disabled={saving}>
                取消
              </button>
              <button
                type="button"
                className="clip-item-editor-btn clip-item-editor-btn-primary"
                onClick={() => void persistDrafts(false)}
                disabled={saving || !!loadError || !surfaceInSync || isFolder}
              >
                {saving ? "保存中…" : previewMode ? "应用预览" : "保存"}
              </button>
            </div>
          </div>
        </div>
      ) : null}
    </div>
  );
}
