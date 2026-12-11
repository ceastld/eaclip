import type { ClipItemDto } from "../core/apiClient";
import wepayQr from "@repo-about/wepay.png";

const now = new Date().toISOString();

/** Bundled raster assets for DEV browser preview when ClipHost local-image API is unavailable. */
const DEV_PREVIEW_IMAGE_BY_ID: Readonly<Record<string, string>> = {
  "dev-qp-7": wepayQr
};

/** DEV-only row/detail thumbnail when host image endpoints are not available. */
export function resolveQuickPasteDevPreviewImageSrc(item: ClipItemDto): string | null {
  if (!import.meta.env.DEV || !item.id) {
    return null;
  }
  return DEV_PREVIEW_IMAGE_BY_ID[item.id] ?? null;
}

function clipItem(id: string, partial: Partial<ClipItemDto> & Pick<ClipItemDto, "kind">): ClipItemDto {
  return {
    id,
    title: partial.title ?? "",
    summary: partial.summary ?? "",
    displayText: partial.displayText ?? partial.summary ?? partial.title ?? "",
    highlightedText: partial.highlightedText ?? partial.displayText ?? partial.summary ?? "",
    fileCount: partial.fileCount ?? partial.filePaths?.length ?? 0,
    filePaths: partial.filePaths ?? [],
    isTop: partial.isTop ?? false,
    kind: partial.kind,
    sourceProcessName: partial.sourceProcessName ?? "dev-preview",
    createTime: partial.createTime ?? now,
    hasDetails: partial.hasDetails ?? true,
    textLength: partial.textLength,
    imageSizeBytes: partial.imageSizeBytes,
    imRichOrigin: partial.imRichOrigin,
    imRichSegments: partial.imRichSegments
  };
}

export const quickPasteDevPreviewItems: readonly ClipItemDto[] = [
  clipItem("dev-qp-1", {
    kind: "TextClipItem",
    title: "短文本",
    displayText: "npm run dev",
    summary: "npm run dev"
  }),
  clipItem("dev-qp-1b", {
    kind: "TextClipItem",
    title: "路径",
    displayText: "C:\\Projects\\quicker\\README.md",
    summary: "C:\\Projects\\quicker\\README.md"
  }),
  clipItem("dev-qp-2", {
    kind: "TextClipItem",
    title: "代码片段",
    displayText:
      "export function AppShell(): JSX.Element {\n  const location = useLocation();\n  return <div className=\"app-shell\" />;\n}",
    summary: "export function AppShell()",
    textLength: 120
  }),
  clipItem("dev-qp-3", {
    kind: "TextClipItem",
    title: "长文本",
    displayText:
      "快捷粘贴界面用于在按住 Alt 时预览最近剪贴记录，并通过连按反引号切换条目。松开 Alt 后粘贴当前选中项。此样例用于浏览器开发预览，无需连接 ClipHost。",
    summary: "快捷粘贴界面用于在按住 Alt 时预览最近剪贴记录",
    textLength: 96,
    isTop: true
  }),
  clipItem("dev-qp-4", {
    kind: "TextClipItem",
    title: "颜色",
    displayText: "#3b82f6",
    summary: "#3b82f6"
  }),
  clipItem("dev-qp-5", {
    kind: "FileClipItem",
    title: "文件",
    displayText: "readme.txt 等 3 个文件",
    summary: "readme.txt",
    fileCount: 3,
    filePaths: [
      "C:\\Users\\Public\\Documents\\readme.txt",
      "D:\\Projects\\notes.md",
      "\\\\server\\share\\report.pdf"
    ]
  }),
  clipItem("dev-qp-6", {
    kind: "LinkClipItem",
    title: "链接",
    displayText: "Quicker 官网 — https://getquicker.net",
    summary: "https://getquicker.net"
  }),
  clipItem("dev-qp-7", {
    kind: "ImageClipItem",
    title: "截图",
    displayText: "screenshot.png",
    summary: "screenshot.png",
    filePaths: ["C:\\Users\\Public\\Pictures\\screenshot.png"],
    fileCount: 1,
    imageSizeBytes: 128_000
  }),
  clipItem("dev-qp-8", {
    kind: "HtmlClipItem",
    title: "HTML 片段",
    displayText: "段落标题与正文摘要（已去除标签）",
    summary: "段落标题与正文摘要",
    textLength: 42
  }),
  clipItem("dev-qp-9", {
    kind: "QQRichTextItem",
    title: "IM 图文",
    displayText: "项目进度更新了 [表情] 详见附件 report.pdf",
    summary: "项目进度更新了",
    imRichOrigin: "qq",
    imRichSegments: [
      { kind: "text", text: "项目进度更新了，" },
      { kind: "placeholder", text: "[表情]" },
      { kind: "text", text: " 详见附件 " },
      { kind: "file", path: "D:\\Projects\\report.pdf" }
    ]
  })
];

/** Mock host state for DEV browser preview of /overlay/quick-paste. */
export function buildQuickPasteDevPreviewState(activeIndex = 3): {
  visible: boolean;
  activeIndex: number;
  hoverCancel: boolean;
  items: ClipItemDto[];
  totalCount: number;
  anchorScreenX: number;
  anchorScreenY: number;
  panelWidthPx: number;
  panelHeightPx: number;
  previewWidthPx: number;
  previewOnLeft: boolean;
  clusterOffsetLeftPx?: number;
  clusterOffsetTopPx?: number;
  workAreaLeftPx: number;
  workAreaTopPx: number;
  workAreaWidthPx: number;
  workAreaHeightPx: number;
  overlayLeftPx?: number;
  overlayTopPx?: number;
  overlayWidthPx?: number;
  overlayHeightPx?: number;
  stateRevision: number;
} {
  const width = typeof window !== "undefined" ? window.innerWidth : 1280;
  const height = typeof window !== "undefined" ? window.innerHeight : 800;
  return {
    visible: true,
    activeIndex,
    hoverCancel: false,
    items: [...quickPasteDevPreviewItems],
    totalCount: quickPasteDevPreviewItems.length,
    anchorScreenX: Math.round(width * 0.58),
    anchorScreenY: Math.round(height * 0.28),
    panelWidthPx: 380,
    panelHeightPx: 0,
    previewWidthPx: 400,
    previewOnLeft: true,
    clusterOffsetLeftPx: 16,
    clusterOffsetTopPx: 16,
    workAreaLeftPx: 0,
    workAreaTopPx: 0,
    workAreaWidthPx: width,
    workAreaHeightPx: height,
    overlayLeftPx: 0,
    overlayTopPx: 0,
    overlayWidthPx: 820,
    overlayHeightPx: 560,
    stateRevision: 1
  };
}
