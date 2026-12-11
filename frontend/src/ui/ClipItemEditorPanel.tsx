import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { clipApi } from "../core/apiClient";
import { isComposingKeyboardEvent } from "../core/editableDom";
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
import {
  filePathsEqual,
  supportsBodyEditing,
  supportsHtmlTabs,
  supportsImTab,
  supportsQqTab,
  type EditorTab
} from "./clipLikeEditorShared";
import { ImRichEditorPanel } from "./ImRichEditorPanel";
import { PanZoomImageViewer } from "./PanZoomImageViewer";
import { ClipItemFilePathListEditor } from "./ClipItemFilePathListEditor";
import { ClipPendingEditSessions } from "../core/clipPendingEditSessions";
import type { ClipItemDetailDto, ClipItemPatchRequest } from "../core/apiClient";

const ClipItemCodeMirrorEditor = lazy(async () => {
  const mod = await import("./ClipItemCodeMirrorEditor");
  return { default: mod.ClipItemCodeMirrorEditor };
});

const ClipItemHtmlRichEditor = lazy(async () => {
  const mod = await import("./ClipItemHtmlRichEditor");
  return { default: mod.ClipItemHtmlRichEditor };
});

/** Empty placeholder while CodeMirror chunk loads — no visible loading copy in the editor area. */
const clipItemCodeMirrorSuspenseFallback = (
  <div className="clip-item-editor-codemirror-fallback" aria-hidden="true" />
);

type HtmlEditSurface = "rich" | "source";

function applyDetailToDrafts(
  d: ClipItemDetailDto,
  setters: {
    setDraftTitle: (v: string) => void;
    setDraftBody: (v: string) => void;
    setDraftHtml: (v: string) => void;
    setDraftQq: (v: string) => void;
    setDraftImSegments: (v: ImRichSegmentDto[]) => void;
    setDraftFilePaths: (v: string[]) => void;
  }
): DraftSnapshot {
  const drafts: DraftSnapshot = {
    draftTitle: d.title ?? "",
    draftBody: d.bodyText ?? "",
    draftHtml: d.htmlData ?? "",
    draftQq: d.qqRichText ?? "",
    draftImSegments: cloneImRichSegments(d.imRichSegments ?? []),
    draftFilePaths: [...(d.filePaths ?? [])]
  };
  setters.setDraftTitle(drafts.draftTitle);
  setters.setDraftBody(drafts.draftBody);
  setters.setDraftHtml(drafts.draftHtml);
  setters.setDraftQq(drafts.draftQq);
  setters.setDraftImSegments([...drafts.draftImSegments]);
  setters.setDraftFilePaths([...drafts.draftFilePaths]);
  return drafts;
}

type DraftSnapshot = {
  readonly draftTitle: string;
  readonly draftBody: string;
  readonly draftHtml: string;
  readonly draftQq: string;
  readonly draftImSegments: readonly ImRichSegmentDto[];
  readonly draftFilePaths: readonly string[];
};

function defaultEditorTab(kind: string): EditorTab {
  if (supportsImTab(kind)) {
    return "im";
  }
  if (supportsHtmlTabs(kind)) {
    return "html";
  }
  return "text";
}

function buildPatch(detail: ClipItemDetailDto, drafts: DraftSnapshot): ClipItemPatchRequest | null {
  const patch: ClipItemPatchRequest = {};
  if (drafts.draftTitle !== (detail.title ?? "")) {
    patch.title = drafts.draftTitle;
  }
  const htmlChanged = supportsHtmlTabs(detail.kind) && drafts.draftHtml !== (detail.htmlData ?? "");
  if (htmlChanged) {
    patch.htmlData = drafts.draftHtml;
    // Derive plain body only when it would actually change — avoids redundant htmlToPlainText work and PATCH churn.
    const nextBodyFromHtml = htmlToPlainText(drafts.draftHtml);
    if (nextBodyFromHtml !== (detail.bodyText ?? "")) {
      patch.bodyText = nextBodyFromHtml;
    }
  } else if (supportsBodyEditing(detail.kind) && !supportsImTab(detail.kind) && drafts.draftBody !== (detail.bodyText ?? "")) {
    patch.bodyText = drafts.draftBody;
    // Plain-text edit cannot be merged back into HTML; drop stored HTML so paste/list state stay consistent.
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
  if (
    patch.title === undefined
    && patch.bodyText === undefined
    && patch.htmlData === undefined
    && patch.qqRichText === undefined
    && patch.filePaths === undefined
  ) {
    return null;
  }
  if (detail.revision) {
    patch.expectedRevision = detail.revision;
  }
  return patch;
}

/**
 * Shared clip item editor body (used by overlay drawer and full-page editor).
 */
export function ClipItemEditorPanel(props: {
  itemId: string;
  onClose: () => void;
  onSaved: () => void;
  /** When true, keep panel open after successful PATCH and sync drafts from response. */
  persistAfterSave: boolean;
  enableEscapeClose: boolean;
}): JSX.Element {
  const { itemId, onClose, onSaved, persistAfterSave, enableEscapeClose } = props;
  const [detail, setDetail] = useState<ClipItemDetailDto | null>(null);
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
  const [textBodySyntaxMode, setTextBodySyntaxMode] = useState<ClipBodySyntaxHighlightMode>("auto");

  const autoTextBodyEditorLanguage = useBodyEditorLanguageOnOpen(
    draftBody,
    itemId,
    detail !== null && detail.id === itemId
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
      draftFilePaths
    }),
    [draftTitle, draftBody, draftHtml, draftQq, draftImSegments, draftFilePaths]
  );

  const detailRef = useRef(detail);
  const draftsRef = useRef(draftsSnapshot);
  const itemIdRef = useRef(itemId);
  const editorLifetimeRef = useRef({ itemId });
  const mountedRef = useRef(true);
  const activeSaveRef = useRef<object | null>(null);
  const saveRequestSeqRef = useRef(0);
  const appliedSaveSeqRef = useRef(0);
  detailRef.current = detail;
  draftsRef.current = draftsSnapshot;
  itemIdRef.current = itemId;
  if (editorLifetimeRef.current.itemId !== itemId) {
    editorLifetimeRef.current = { itemId };
  }

  const onSavedRef = useRef(onSaved);
  const onCloseRef = useRef(onClose);
  onSavedRef.current = onSaved;
  onCloseRef.current = onClose;

  // Each editor instance uses its own host session; the process-wide list session is not an
  // edit lifetime. A failed PATCH deliberately keeps this session pending in the host.
  const editSessionsRef = useRef<ClipPendingEditSessions | null>(null);
  if (editSessionsRef.current === null) {
    editSessionsRef.current = new ClipPendingEditSessions(
      async (id) => (await clipApi.createWebSession(id)).sessionId,
      (sessionId) => clipApi.deleteWebSession(sessionId)
    );
  }
  const pendingWritesRef = useRef(new Map<string, Promise<ClipItemDetailDto>>());
  const successfulWritesRef = useRef(new Map<string, Promise<ClipItemDetailDto>>());
  const activeLoadsRef = useRef(new Map<string, number>());
  const beginEditSession = useCallback((id: string): Promise<string> =>
    editSessionsRef.current!.begin(id), []);

  const endEditSession = useCallback(async (
    id: string,
    noDraftForId = false
  ): Promise<void> => {
    await editSessionsRef.current!.end(
      id,
      async () => {
        let latestWrite = pendingWritesRef.current.get(id);
        while (latestWrite) {
          await latestWrite;
          const nextWrite = pendingWritesRef.current.get(id);
          if (nextWrite === latestWrite) break;
          latestWrite = nextWrite;
        }
      },
      () => (activeLoadsRef.current.get(id) ?? 0) === 0
        || (noDraftForId && detailRef.current?.id !== id)
    );
    if (!editSessionsRef.current!.has(id)) {
      pendingWritesRef.current.delete(id);
      successfulWritesRef.current.delete(id);
    }
  }, []);

  // Serialize every write for one item. An overlay dismiss can unmount this component while
  // Save is in flight; the final flush must wait for that write and use its new revision.
  const persistDraft = useCallback((
    original: ClipItemDetailDto,
    drafts: DraftSnapshot
  ): Promise<ClipItemDetailDto> => {
    const prior = pendingWritesRef.current.get(original.id);
    const request = (async (): Promise<ClipItemDetailDto> => {
      const base = prior ? await prior : original;
      const patch = buildPatch(base, drafts);
      return patch ? clipApi.patchItem(base.id, patch) : base;
    })();
    pendingWritesRef.current.set(original.id, request);
    // Keep a committed baseline independently of a newer pending write. A failed write
    // must not discard a successful revision from a previous selection lifetime.
    void request.then(
      () => { successfulWritesRef.current.set(original.id, request); },
      () => {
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
    const targetId = itemId;
    let cancelled = false;
    activeSaveRef.current = null;
    setSaving(false);
    activeLoadsRef.current.set(targetId, (activeLoadsRef.current.get(targetId) ?? 0) + 1);
    const releaseIfUnused = (): void => {
      // StrictMode cancels and restarts this effect for the same still-mounted editor.
      if ((activeLoadsRef.current.get(targetId) ?? 0) === 0
          && detailRef.current?.id !== targetId)
        void endEditSession(targetId).catch(() => undefined);
    };
    async function load(): Promise<void> {
      setLoadError("");
      setSaveError("");
      try {
        // Do not expose a draft until the backend has acknowledged its pending ID.
        await beginEditSession(targetId);
      } catch (err) {
        if (!cancelled) setLoadError((err as Error).message);
        return;
      }
      if (cancelled) {
        releaseIfUnused();
        return;
      }
      const prevDetail = detailRef.current;
      const prevDrafts = draftsRef.current;
      if (prevDetail?.id === targetId) {
        // A → B → A can return to the still-mounted A draft while B's autosave is in
        // flight. Keep those drafts instead of reloading A from a potentially stale row.
        try {
          const pendingWrite = pendingWritesRef.current.get(targetId);
          if (pendingWrite) await pendingWrite;
        } catch (err) {
          if (!cancelled) setLoadError((err as Error).message);
        }
        return;
      }
      if (prevDetail && prevDetail.id !== targetId) {
        const prevPatch = buildPatch(prevDetail, prevDrafts);
        try {
          await persistDraft(prevDetail, prevDrafts);
          if (prevPatch) {
            if (!cancelled) {
              onSavedRef.current();
            }
          }
          await endEditSession(prevDetail.id).catch(() => undefined);
        } catch (err) {
          // Keep the previous ID pending: its write did not settle successfully.
          if (detailRef.current?.id !== targetId)
            void endEditSession(targetId, true).catch(() => undefined);
          if (!cancelled) setLoadError((err as Error).message);
          return;
        }
      }
      if (cancelled) {
        releaseIfUnused();
        return;
      }
      try {
        const d = await clipApi.detail(targetId);
        if (cancelled || d.id !== targetId) {
          if (cancelled) releaseIfUnused();
          else if (detailRef.current?.id !== targetId)
            void endEditSession(targetId, true).catch(() => undefined);
          return;
        }
        setDetail(d);
        applyDetailToDrafts(d, {
          setDraftTitle,
          setDraftBody,
          setDraftHtml,
          setDraftQq,
          setDraftImSegments,
          setDraftFilePaths
        });
        setTab(defaultEditorTab(d.kind));
        setPropsOpen(false);
      } catch (err) {
        if (!cancelled) {
          setLoadError((err as Error).message);
          setDetail(null);
        }
        if (cancelled) releaseIfUnused();
        else if (detailRef.current?.id !== targetId)
          void endEditSession(targetId, true).catch(() => undefined);
      }
    }
    void load();
    return () => {
      cancelled = true;
      const remaining = (activeLoadsRef.current.get(targetId) ?? 1) - 1;
      if (remaining > 0) activeLoadsRef.current.set(targetId, remaining);
      else activeLoadsRef.current.delete(targetId);
    };
  }, [itemId, beginEditSession, endEditSession, persistDraft]);

  useEffect(() => {
    setHtmlEditSurface("rich");
    setTextBodySyntaxMode("auto");
  }, [itemId]);

  const silentFlushRef = useRef<() => Promise<void>>(async () => {});
  silentFlushRef.current = async (): Promise<void> => {
    const d = detailRef.current;
    if (!d) {
      return;
    }
    const starting = editSessionsRef.current!.starting(d.id);
    if (starting) await starting.catch(() => undefined);
    const closing = editSessionsRef.current!.closing(d.id);
    if (closing) {
      await closing.catch(() => undefined);
      return;
    }
    if (!editSessionsRef.current!.has(d.id)) {
      return;
    }
    const patch = buildPatch(d, draftsRef.current);
    try {
      await persistDraft(d, draftsRef.current);
      if (patch) onSavedRef.current();
      await endEditSession(d.id).catch(() => undefined);
    } catch {
      // Do not release the pending ID when an unmounted editor's save fails.
    }
  };

  const unmountFlushTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(() => {
    mountedRef.current = true;
    // React StrictMode immediately re-runs effects after a simulated cleanup. The next task
    // distinguishes that rehearsal from a real unmount without dropping the pending owner.
    if (unmountFlushTimerRef.current !== null) {
      clearTimeout(unmountFlushTimerRef.current);
      unmountFlushTimerRef.current = null;
    }
    return () => {
      mountedRef.current = false;
      unmountFlushTimerRef.current = setTimeout(() => {
        unmountFlushTimerRef.current = null;
        void silentFlushRef.current();
      }, 0);
    };
  }, []);

  const saveCurrentDraft = useCallback(async (closeAfter: boolean): Promise<void> => {
    const targetId = itemIdRef.current;
    const d = detailRef.current;
    if (!targetId || !d) {
      if (closeAfter) onCloseRef.current();
      return;
    }
    if (d.id !== targetId || !mountedRef.current) return;
    const submittedDrafts = draftsRef.current;
    const lifetime = editorLifetimeRef.current;
    const request = { sequence: ++saveRequestSeqRef.current };
    activeSaveRef.current = request;
    const ownsUi = (): boolean => mountedRef.current
      && editorLifetimeRef.current === lifetime
      && activeSaveRef.current === request;
    const patch = buildPatch(d, submittedDrafts);
    try {
      setSaving(true);
      setSaveError("");
      const dto = await persistDraft(d, submittedDrafts);
      // The latest committed revision remains the baseline for continued editing. A
      // reply for a different selection must never replace that selection's detail.
      if (mountedRef.current && editorLifetimeRef.current === lifetime
          && itemIdRef.current === d.id && request.sequence >= appliedSaveSeqRef.current) {
        appliedSaveSeqRef.current = request.sequence;
        detailRef.current = dto;
        setDetail(dto);
      }
      if (patch) onSavedRef.current();
      if (!ownsUi()) return;
      // Saving and closing leave the surface editable. If input changed while the
      // request waited, retain that draft and keep the editor open for its next save.
      if (draftsRef.current === submittedDrafts) {
        draftsRef.current = applyDetailToDrafts(dto, {
          setDraftTitle,
          setDraftBody,
          setDraftHtml,
          setDraftQq,
          setDraftImSegments,
          setDraftFilePaths
        });
        if (closeAfter) onCloseRef.current();
      }
    } catch (err) {
      if (ownsUi()) setSaveError((err as Error).message);
    } finally {
      if (ownsUi()) {
        activeSaveRef.current = null;
        setSaving(false);
      }
    }
  }, [persistDraft]);

  const leaveWithAutosave = useCallback(async (): Promise<void> => {
    await saveCurrentDraft(true);
  }, [saveCurrentDraft]);

  useEffect(() => {
    if (!enableEscapeClose) {
      return;
    }
    const onKey = (event: globalThis.KeyboardEvent): void => {
      if (event.key === "Escape" && !isComposingKeyboardEvent(event)) {
        void leaveWithAutosave();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
    };
  }, [enableEscapeClose, leaveWithAutosave]);

  const handleSave = useCallback(async () => {
    await saveCurrentDraft(!persistAfterSave);
  }, [persistAfterSave, saveCurrentDraft]);

  /** True when `detail` matches the current `itemId` (not showing previous item while loading the next). */
  const surfaceInSync = detail !== null && detail.id === itemId;
  const kind = detail?.kind ?? "";
  const showTextTabs = supportsHtmlTabs(kind);
  const showImTab = supportsImTab(kind);
  const showQqTab = supportsQqTab(kind);
  const showBody = supportsBodyEditing(kind);
  const showTextBodySyntaxInFooter =
    surfaceInSync && showBody && ((!showTextTabs && !showImTab) || tab === "text");

  return (
    <div className="clip-item-editor-panel-root">
      <div className="clip-item-editor-head">
        <h2 id="clip-item-editor-title" className="clip-item-editor-title">
          编辑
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
            onClick={() => void leaveWithAutosave()}
            aria-label="关闭"
          >
            ×
          </button>
        </div>
      </div>

      {loadError ? (
        <p className="clip-item-editor-error">{loadError}</p>
      ) : null}

      {detail === null && !loadError ? (
        <div className="clip-item-editor-body-busy" aria-busy="true" />
      ) : null}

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
                disabled={!surfaceInSync}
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
              </div>
            ) : null}
          </div>

          {showBody && showImTab && tab === "im" ? (
            <ImRichEditorPanel
              origin={normalizeImRichOrigin(detail.imRichOrigin)}
              segments={draftImSegments}
              onChange={setDraftImSegments}
              disabled={!surfaceInSync}
            />
          ) : null}

          {detail.kind === "ImageClipItem" ? (
            <div className="clip-item-editor-media">
              <PanZoomImageViewer
                key={detail.id}
                src={clipApi.imageUrl(detail.id)}
                alt=""
                toolbarAriaLabel="图片预览"
              />
              <p className="clip-item-editor-muted">图片项仅支持修改标题；像素内容请在桌面端处理。</p>
            </div>
          ) : null}

          {detail.kind === "FileClipItem" ? (
            <div className="clip-item-editor-files">
              <ClipItemFilePathListEditor
                documentKey={detail.id}
                paths={draftFilePaths}
                onChange={setDraftFilePaths}
                disabled={!surfaceInSync}
                idPrefix="clip-item-editor-fp"
              />
            </div>
          ) : null}

          {showBody && !showTextTabs ? (
            <div
              className="clip-item-editor-field clip-item-editor-field-grow"
              role="group"
              aria-label="内容"
            >
              <span className="clip-item-editor-label">内容</span>
              <Suspense fallback={clipItemCodeMirrorSuspenseFallback}>
                <ClipItemCodeMirrorEditor
                  documentKey={detail.id}
                  value={draftBody}
                  onChange={setDraftBody}
                  language={textBodyEditorLanguage}
                  disabled={!surfaceInSync}
                />
              </Suspense>
            </div>
          ) : null}

          {showBody && showTextTabs && tab === "text" ? (
            <div className="clip-item-editor-field clip-item-editor-field-grow" role="group" aria-label="文本">
              <Suspense fallback={clipItemCodeMirrorSuspenseFallback}>
                <ClipItemCodeMirrorEditor
                  documentKey={detail.id}
                  value={draftBody}
                  onChange={setDraftBody}
                  language={textBodyEditorLanguage}
                  disabled={!surfaceInSync}
                />
              </Suspense>
            </div>
          ) : null}

          {showBody && showTextTabs && tab === "html" ? (
            <div className="clip-item-editor-field clip-item-editor-field-grow clip-item-editor-html-tab">
              <div className="clip-item-editor-html-tab-head">
                {htmlEditSurface === "rich" ? (
                  <p
                    className="clip-item-editor-html-mode-hint clip-item-editor-muted"
                    title="可视化适合日常排版；整页或复杂 HTML 请切换到「源码」以免被规范化裁剪。"
                  >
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
                <Suspense fallback={clipItemCodeMirrorSuspenseFallback}>
                  <ClipItemHtmlRichEditor
                    documentKey={detail.id}
                    value={draftHtml}
                    onChange={setDraftHtml}
                    disabled={!surfaceInSync}
                  />
                </Suspense>
              ) : (
                <Suspense fallback={clipItemCodeMirrorSuspenseFallback}>
                  <ClipItemCodeMirrorEditor
                    documentKey={detail.id}
                    value={draftHtml}
                    onChange={setDraftHtml}
                    language="html"
                    mono
                    disabled={!surfaceInSync}
                  />
                </Suspense>
              )}
            </div>
          ) : null}

          {showBody && showImTab && tab === "qq" ? (
            <div
              className="clip-item-editor-field clip-item-editor-field-grow"
              role="group"
              aria-label="QQ富文本"
            >
              <span className="clip-item-editor-label">QQ富文本</span>
              <Suspense fallback={clipItemCodeMirrorSuspenseFallback}>
                <ClipItemCodeMirrorEditor
                  documentKey={detail.id}
                  value={draftQq}
                  onChange={setDraftQq}
                  language="plaintext"
                  mono
                  disabled={!surfaceInSync}
                />
              </Suspense>
            </div>
          ) : null}

          {!showBody && detail.kind !== "ImageClipItem" && detail.kind !== "FileClipItem" ? (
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
                <span className="clip-item-editor-prop-k">置顶</span>
                <span className="clip-item-editor-prop-v">{detail.isTop ? "是" : "否"}</span>
              </div>
              <div className="clip-item-editor-prop-row">
                <span className="clip-item-editor-prop-k">创建</span>
                <span className="clip-item-editor-prop-v">{detail.createTime}</span>
              </div>
              {detail.sourceProcessName ? (
                <div className="clip-item-editor-prop-row">
                  <span className="clip-item-editor-prop-k">来源</span>
                  <span className="clip-item-editor-prop-v">{detail.sourceProcessName}</span>
                </div>
              ) : null}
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
                onClick={() => void handleSave()}
                disabled={saving || !!loadError || !surfaceInSync}
              >
                {saving ? "保存中…" : "保存"}
              </button>
            </div>
          </div>
        </div>
      ) : null}
    </div>
  );
}
