export type ImRichOriginToken = "qq" | "wechat" | "wework" | "unknown";

export type ImRichSegmentKind = "text" | "image" | "file" | "placeholder";

export interface ImRichSegmentDto {
  kind: ImRichSegmentKind;
  text?: string | null;
  path?: string | null;
}

/** Max inline thumbnail height for IM rich list-row previews (QQ-style compact inline paste). */
export const IM_RICH_MIXED_PREVIEW_COMPACT_IMAGE_MAX_HEIGHT_PX = 56;

/** Max inline thumbnail height for IM rich editor / non-compact previews. */
export const IM_RICH_MIXED_PREVIEW_IMAGE_MAX_HEIGHT_PX = 90;

export function isImRichClipKind(kind: string): boolean {
  return kind === "QQRichTextItem";
}

export function imRichOriginLabel(origin: string | null | undefined): string {
  switch ((origin ?? "").trim().toLowerCase()) {
    case "qq":
      return "QQ";
    case "wechat":
      return "微信";
    case "wework":
      return "企业微信";
    default:
      return "IM";
  }
}

const QQ_TYPE_TEXT = 0;
const QQ_TYPE_IMAGE = 3;
const QQ_TYPE_FILE = 4;
const WECHAT_TYPE_TEXT = 0;
const WECHAT_TYPE_IMAGE = 1;
const WECHAT_TYPE_FILE = 3;

function editElementXml(typeCode: number, data?: string, filepath?: string): string {
  const inner = data ? `<![CDATA[${data}]]>` : "";
  const pathAttr = filepath ? ` filepath="${filepath}"` : "";
  return `<EditElement type="${typeCode}"${pathAttr}>${inner}</EditElement>`;
}

/** Rebuild QQ_Unicode_RichEdit_Format envelope from edited segments (client-side, matches server mapper). */
export function buildQqRichTextFromSegments(
  segments: readonly ImRichSegmentDto[],
  origin: ImRichOriginToken,
  newlineBetween = true
): string {
  const useWeChat = origin === "wechat" || origin === "wework";
  const fragments = segments.map((segment) => {
    switch (segment.kind) {
      case "image": {
        const path = (segment.path ?? "").trim();
        return useWeChat
          ? editElementXml(WECHAT_TYPE_IMAGE, undefined, path)
          : editElementXml(QQ_TYPE_IMAGE, undefined, path);
      }
      case "file": {
        const path = (segment.path ?? "").trim();
        return useWeChat
          ? editElementXml(WECHAT_TYPE_FILE, undefined, path)
          : editElementXml(QQ_TYPE_FILE, undefined, path);
      }
      case "placeholder":
        return editElementXml(useWeChat ? WECHAT_TYPE_TEXT : QQ_TYPE_TEXT, segment.text ?? "[emoji]");
      default:
        return editElementXml(useWeChat ? WECHAT_TYPE_TEXT : QQ_TYPE_TEXT, segment.text ?? "");
    }
  });

  const sep = newlineBetween ? editElementXml(QQ_TYPE_TEXT, "\r\n") : "";
  const root = useWeChat ? "WeChatRichEditFormat" : "QQRichEditFormat";
  return `<${root}>${fragments.join(sep)}</${root}>`;
}

export function imRichSegmentsPlainSummary(segments: readonly ImRichSegmentDto[]): string {
  return segments
    .map((s) => {
      if (s.kind === "text" || s.kind === "placeholder") {
        return (s.text ?? "").trim();
      }
      if (s.kind === "image") {
        return "[图片]";
      }
      if (s.kind === "file") {
        const path = (s.path ?? "").trim();
        const slash = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
        return slash >= 0 ? `[文件:${path.slice(slash + 1)}]` : "[文件]";
      }
      return "";
    })
    .filter(Boolean)
    .join("");
}

export function imRichSegmentsEqual(a: readonly ImRichSegmentDto[], b: readonly ImRichSegmentDto[]): boolean {
  if (a.length !== b.length) {
    return false;
  }
  return a.every((seg, i) => {
    const other = b[i];
    return seg.kind === other.kind && (seg.text ?? "") === (other.text ?? "") && (seg.path ?? "") === (other.path ?? "");
  });
}

export function cloneImRichSegments(segments: readonly ImRichSegmentDto[]): ImRichSegmentDto[] {
  return segments.map((s) => ({ kind: s.kind, text: s.text ?? null, path: s.path ?? null }));
}

export function normalizeImRichOrigin(origin: string | null | undefined): ImRichOriginToken {
  const token = (origin ?? "").trim().toLowerCase();
  if (token === "qq" || token === "wechat" || token === "wework") {
    return token;
  }
  return "unknown";
}
