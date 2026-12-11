import { useEffect, useMemo, useState, type CSSProperties, type ReactNode } from "react";
import type { ClipItemDto, ClipPinOverlayProviderApi } from "../core/apiClient";
import { clipApi } from "../core/apiClient";
import type { QuickPasteArmedAction } from "../core/quickPasteArmedAction";
import type { QuickPasteRowActionsConfig } from "../core/quickPasteRowActions";
import { isTextLikeClipKind } from "../core/clipKindUi";
import {
  computeClipRasterImageDisplaySize,
  getClipImageDpiCompensationZoomStyle
} from "../core/clipRasterDisplayScale";
import {
  cssBackgroundForInlineSwatch,
  renderTextWithInlineColorSwatches
} from "../core/colorInlineTokens";
import { ClipListLocalImagePreview } from "./ClipListLocalImagePreview";
import { QuickPasteActionChip } from "./QuickPasteActionChip";
import { quickPasteRowText, resolveQuickPasteDisplayImageSrc } from "./QuickPasteItemRow";

const DETAIL_FETCH_THRESHOLD = 900;

export type QuickPastePreviewMode = "image" | "text" | "file" | "color" | "empty";

export function resolveQuickPastePreviewMode(item: ClipItemDto): QuickPastePreviewMode {
  if (resolveQuickPasteDisplayImageSrc(item)) {
    return "image";
  }

  const text = quickPasteRowText(item);
  if (item.kind === "FileClipItem") {
    return "file";
  }

  if (text && cssBackgroundForInlineSwatch(text.trim()) && !/\s/.test(text.trim())) {
    return "color";
  }

  if (isTextLikeClipKind(item.kind) || text) {
    return "text";
  }

  return "empty";
}

function listPreviewText(item: ClipItemDto): string {
  return (item.displayText || item.summary || item.title || "").trim();
}

type QuickPasteDetailPreviewProps = {
  item: ClipItemDto;
  armedAction: QuickPasteArmedAction | null;
  maxHeightPx?: number;
  rowActionsConfig?: QuickPasteRowActionsConfig;
  pinProvider?: ClipPinOverlayProviderApi | null;
  /** When false, omit QP action chips (host UI supplies its own action bar). Default true. */
  showActions?: boolean;
};

type QuickPastePreviewFrameProps = {
  item: ClipItemDto;
  armedAction: QuickPasteArmedAction | null;
  rowActionsConfig?: QuickPasteRowActionsConfig;
  pinProvider?: ClipPinOverlayProviderApi | null;
  showActions: boolean;
  className: string;
  style?: CSSProperties;
  ariaLabel: string;
  children: ReactNode;
};

function QuickPastePreviewFrame(props: QuickPastePreviewFrameProps): JSX.Element {
  const { item, armedAction, rowActionsConfig, pinProvider, showActions, className, style, ariaLabel, children } =
    props;
  return (
    <aside className={className} style={style} aria-label={ariaLabel}>
      {showActions ? (
        <QuickPasteActionChip
          item={item}
          armedAction={armedAction}
          rowActionsConfig={rowActionsConfig}
          pinProvider={pinProvider}
        />
      ) : null}
      {children}
    </aside>
  );
}

/** Side preview pane for the active quick-paste item (long text, images, files). */
export function QuickPasteDetailPreview(props: QuickPasteDetailPreviewProps): JSX.Element {
  const { item, armedAction, maxHeightPx, rowActionsConfig, pinProvider, showActions = true } = props;
  const mode = useMemo(() => resolveQuickPastePreviewMode(item), [item]);
  const imageSrc = useMemo(() => resolveQuickPasteDisplayImageSrc(item), [item]);
  const [imageDisplaySize, setImageDisplaySize] = useState<{ dispW: number; dispH: number } | undefined>(
    undefined
  );
  const dpiZoomStyle = useMemo(() => getClipImageDpiCompensationZoomStyle() ?? undefined, []);
  const [bodyText, setBodyText] = useState<string | null>(null);
  const [loadingDetail, setLoadingDetail] = useState(false);

  useEffect(() => {
    setImageDisplaySize(undefined);
  }, [imageSrc]);

  useEffect(() => {
    setBodyText(null);
    if (mode !== "text" || !item.id) {
      setLoadingDetail(false);
      return;
    }

    const listText = listPreviewText(item);
    const scalarLen = item.textLength ?? listText.length;
    const needsDetail =
      scalarLen > DETAIL_FETCH_THRESHOLD ||
      listText.endsWith("...") ||
      /\r|\n/.test(listText);

    if (!needsDetail) {
      setBodyText(listText);
      return;
    }

    let cancelled = false;
    setLoadingDetail(true);
    void clipApi
      .detail(item.id)
      .then((detail) => {
        if (cancelled) {
          return;
        }
        const full = (detail.bodyText || detail.summary || detail.title || listText).trim();
        setBodyText(full || listText);
      })
      .catch(() => {
        if (!cancelled) {
          setBodyText(listText);
        }
      })
      .finally(() => {
        if (!cancelled) {
          setLoadingDetail(false);
        }
      });

    return () => {
      cancelled = true;
    };
  }, [item.id, item.textLength, item.title, item.summary, item.displayText, mode]);

  const inlineStyle =
    typeof maxHeightPx === "number" && maxHeightPx > 0
      ? { maxHeight: `${maxHeightPx}px` }
      : undefined;

  const imageMaxHeightPx =
    typeof maxHeightPx === "number" && maxHeightPx > 0 ? maxHeightPx : 520;

  if (mode === "image" && imageSrc) {
    const caption = quickPasteRowText(item);
    return (
      <QuickPastePreviewFrame
        item={item}
        armedAction={armedAction}
        rowActionsConfig={rowActionsConfig}
        pinProvider={pinProvider}
        showActions={showActions}
        className="quick-paste-overlay-preview quick-paste-overlay-preview--image"
        ariaLabel="内容预览"
      >
        <ClipListLocalImagePreview
          previewKey={item.id || imageSrc}
          imageSrc={imageSrc}
          alt={caption || "image"}
          maxHeightPx={imageMaxHeightPx}
          displaySize={imageDisplaySize}
          zoomStyle={dpiZoomStyle}
          wrapClassName="quick-paste-overlay-preview__image-wrap"
          imgClassName="quick-paste-overlay-preview__image"
          onImageLoaded={(_key, event) => {
            const img = event.currentTarget;
            if (!img.naturalWidth || !img.naturalHeight) {
              return;
            }
            setImageDisplaySize(
              computeClipRasterImageDisplaySize(
                img.naturalWidth,
                img.naturalHeight,
                imageMaxHeightPx
              )
            );
          }}
          onMouseEnterPreview={() => undefined}
          onMouseLeavePreview={() => undefined}
        />
        {caption ? <div className="quick-paste-overlay-preview__caption">{caption}</div> : null}
      </QuickPastePreviewFrame>
    );
  }

  if (mode === "color") {
    const color = quickPasteRowText(item).trim();
    const bg = cssBackgroundForInlineSwatch(color);
    return (
      <QuickPastePreviewFrame
        item={item}
        armedAction={armedAction}
        rowActionsConfig={rowActionsConfig}
        pinProvider={pinProvider}
        showActions={showActions}
        className="quick-paste-overlay-preview quick-paste-overlay-preview--color"
        style={inlineStyle}
        ariaLabel="颜色预览"
      >
        <div className="quick-paste-overlay-preview__color-block">
          {bg ? (
            <span className="quick-paste-overlay-preview__color-swatch" style={{ backgroundColor: bg }} aria-hidden />
          ) : null}
          <span className="quick-paste-overlay-preview__color-value">{color}</span>
        </div>
      </QuickPastePreviewFrame>
    );
  }

  if (mode === "file") {
    const paths = item.filePaths ?? [];
    const count = item.fileCount || paths.length;
    return (
      <QuickPastePreviewFrame
        item={item}
        armedAction={armedAction}
        rowActionsConfig={rowActionsConfig}
        pinProvider={pinProvider}
        showActions={showActions}
        className="quick-paste-overlay-preview quick-paste-overlay-preview--file"
        style={inlineStyle}
        ariaLabel="文件预览"
      >
        <div className="quick-paste-overlay-preview__content-card">
          <div className="quick-paste-overlay-preview__label">文件 · {count}</div>
          <ul className="quick-paste-overlay-preview__file-list">
            {paths.length > 0
              ? paths.map((path) => {
                  const name = path.split(/[\\/]/).pop() || path;
                  return (
                    <li key={path} className="quick-paste-overlay-preview__file-item" title={path}>
                      {name}
                    </li>
                  );
                })
              : (
                <li className="quick-paste-overlay-preview__file-item">{quickPasteRowText(item) || "文件"}</li>
              )}
          </ul>
        </div>
      </QuickPastePreviewFrame>
    );
  }

  if (mode === "text") {
    const listText = listPreviewText(item);
    const text = bodyText ?? listText;
    return (
      <QuickPastePreviewFrame
        item={item}
        armedAction={armedAction}
        rowActionsConfig={rowActionsConfig}
        pinProvider={pinProvider}
        showActions={showActions}
        className="quick-paste-overlay-preview quick-paste-overlay-preview--text"
        style={inlineStyle}
        ariaLabel="文本预览"
      >
        <div className="quick-paste-overlay-preview__content-card">
          <div
            className={[
              "quick-paste-overlay-preview__text",
              loadingDetail ? "quick-paste-overlay-preview__text--loading" : ""
            ]
              .filter(Boolean)
              .join(" ")}
          >
            {text
              ? renderTextWithInlineColorSwatches(text, `qp_preview_${item.id}`)
              : <span className="quick-paste-overlay-preview__muted">空文本</span>}
          </div>
        </div>
      </QuickPastePreviewFrame>
    );
  }

  return (
    <QuickPastePreviewFrame
      item={item}
      armedAction={armedAction}
      rowActionsConfig={rowActionsConfig}
      pinProvider={pinProvider}
      showActions={showActions}
      className="quick-paste-overlay-preview"
      style={inlineStyle}
      ariaLabel="内容预览"
    >
      <div className="quick-paste-overlay-preview__muted">无预览</div>
    </QuickPastePreviewFrame>
  );
}
