import type { GpuiAlignmentHistoryListProps } from "./GpuiAlignmentHistoryList";
import type { NextIconName } from "./GpuiAlignmentNextStage";

type HistoryItem = GpuiAlignmentHistoryListProps["items"][number];

export type EditorKind = "TextClipItem" | "HtmlClipItem" | "QQRichTextItem" | "ImageClipItem"
  | "FileClipItem" | "LinkClipItem" | "CmdClipItem" | "ActionClipItem" | "StepClipItem" | "FavoriteClipItem";
export type EditorMode = "text" | "html" | "qq" | "image" | "files" | "link" | "command" | "action" | "steps" | "folder" | "unsupported";

/** Fields mirror the existing native editor. The stage never persists these to a host. */
export type EditorDraft = {
  title: string;
  text: string;
  html: string;
  qq: string;
  filePaths: string[];
  executeParam: string;
  stepData: string;
  command: string;
  linkUrl: string;
  linkTitle: string;
};

export type EditorSample = HistoryItem & {
  target: "history" | "favorite";
  html: string;
  qq: string;
  executeParam: string;
  stepData: string;
  command: string;
  linkUrl: string;
  linkTitle: string;
  sourceUrl?: string;
  imageFormat?: string;
  imageBytes?: number;
  actionName?: string;
  children?: readonly { name: string; kind: EditorKind }[];
  /** Static, escaped fixture markup only. Never build this value from an edited source field. */
  previewHtml: string;
};

export type EditorPresentation = {
  label: string;
  icon: NextIconName;
  mode: EditorMode;
  contentLabel: string;
  /** History action/link/command/step payloads are deliberately read-only. */
  editableFields: readonly (keyof EditorDraft)[];
};

export type EditorProperty = { label: string; value: string; mono?: boolean; fullWidth?: boolean };

const KIND_PRESENTATIONS: Record<EditorKind, Omit<EditorPresentation, "editableFields">> = {
  TextClipItem: { label: "纯文本", icon: "text", mode: "text", contentLabel: "文本内容" },
  HtmlClipItem: { label: "HTML 富文本", icon: "code", mode: "html", contentLabel: "富文本内容" },
  QQRichTextItem: { label: "QQ 图文", icon: "clipboard", mode: "qq", contentLabel: "图文内容" },
  ImageClipItem: { label: "图片", icon: "image", mode: "image", contentLabel: "图片预览" },
  FileClipItem: { label: "文件", icon: "file", mode: "files", contentLabel: "文件路径" },
  LinkClipItem: { label: "链接", icon: "link", mode: "link", contentLabel: "URL" },
  CmdClipItem: { label: "命令", icon: "code", mode: "command", contentLabel: "命令" },
  ActionClipItem: { label: "Quicker 动作", icon: "play", mode: "action", contentLabel: "运行参数" },
  StepClipItem: { label: "Quicker 步骤", icon: "list", mode: "steps", contentLabel: "步骤数据" },
  FavoriteClipItem: { label: "收藏夹", icon: "folder-closed", mode: "folder", contentLabel: "收藏夹内容" }
};

export const EDITOR_KIND_OPTIONS = (Object.entries(KIND_PRESENTATIONS) as [EditorKind, Omit<EditorPresentation, "editableFields">][])
  .map(([kind, presentation]) => ({ kind, ...presentation }));

function escapeHtml(value: string): string {
  return value.replace(/[&<>"']/g, (character) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[character]!));
}

function textPreview(text: string): string {
  return `<p>${escapeHtml(text).replace(/\r?\n/g, "<br>")}</p>`;
}

/** Preserve every existing list identity and its words; add only fixture editor metadata. */
export function editorSampleFromItem(item: HistoryItem): EditorSample {
  return {
    ...item, filePaths: [...item.filePaths], target: "history", html: item.kind === "HtmlClipItem" ? textPreview(item.text) : "",
    qq: "", executeParam: "", stepData: "", command: "", linkUrl: "", linkTitle: "",
    ...(item.kind === "ImageClipItem" ? { imageFormat: "PNG" } : {}),
    ...(item.kind === "HtmlClipItem" ? { sourceUrl: "https://example.com/clip/design-alignment" } : {}),
    previewHtml: textPreview(item.text)
  };
}

export function editorDraftForSample(sample: EditorSample): EditorDraft {
  return {
    title: sample.title, text: sample.text, html: sample.html, qq: sample.qq, filePaths: [...sample.filePaths],
    executeParam: sample.executeParam, stepData: sample.stepData, command: sample.command,
    linkUrl: sample.linkUrl, linkTitle: sample.kind === "LinkClipItem" ? sample.title : sample.linkTitle
  };
}

export function editorPresentation(sample: EditorSample): EditorPresentation {
  const presentation = KIND_PRESENTATIONS[sample.kind as EditorKind]
    ?? { label: "其他条目", icon: "clipboard" as const, mode: "unsupported" as const, contentLabel: "条目数据" };
  const fields: (keyof EditorDraft)[] = ["title"];
  if (sample.kind === "TextClipItem") fields.push("text");
  if (sample.kind === "HtmlClipItem") fields.push("text", "html");
  if (sample.kind === "QQRichTextItem") fields.push("qq");
  if (sample.kind === "FileClipItem") fields.push("filePaths");
  if (sample.target === "favorite") {
    if (sample.kind === "LinkClipItem") fields.push("linkUrl", "linkTitle");
    if (sample.kind === "CmdClipItem") fields.push("command");
    if (sample.kind === "ActionClipItem") fields.push("executeParam");
    if (sample.kind === "StepClipItem") fields.push("stepData");
  }
  // Native history payloads of these special kinds expose their original data
  // rather than presenting an editable favorite-only command/URL field.
  const historyPayload = sample.target === "history"
    && ["LinkClipItem", "CmdClipItem", "ActionClipItem", "StepClipItem"].includes(sample.kind);
  return { ...presentation, ...(historyPayload ? { mode: "unsupported" as const, contentLabel: "条目数据" } : {}), editableFields: fields };
}

/** Count code points, so an emoji is not shown as two characters. */
export function editorTextStats(value: string): { characters: number; lines: number } {
  return { characters: Array.from(value).length, lines: value ? value.split(/\r\n|\r|\n/).length : 0 };
}

export function editorFileName(path: string): string {
  return path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || path;
}

export function editorFormatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function editorFormatTime(value: string): string {
  const instant = new Date(value);
  if (!Number.isFinite(instant.getTime())) return value || "—";
  // Local time matches the rest of the application; show the offset explicitly.
  const pad = (number: number) => String(number).padStart(2, "0");
  const offset = -instant.getTimezoneOffset();
  const zone = `UTC${offset < 0 ? "−" : "+"}${pad(Math.floor(Math.abs(offset) / 60))}:${pad(Math.abs(offset) % 60)}`;
  return `${instant.getFullYear()}-${pad(instant.getMonth() + 1)}-${pad(instant.getDate())} ${pad(instant.getHours())}:${pad(instant.getMinutes())}:${pad(instant.getSeconds())} (${zone})`;
}

/** Human-readable metadata and derived display facts, with technical identity last. */
export function editorProperties(sample: EditorSample, draft: EditorDraft): EditorProperty[] {
  const properties: EditorProperty[] = [
    { label: "类型", value: editorPresentation(sample).label },
    { label: "位置", value: sample.target === "favorite" ? "收藏" : "剪贴板历史" }
  ];
  if (["TextClipItem", "HtmlClipItem", "QQRichTextItem"].includes(sample.kind)) {
    const stats = editorTextStats(draft.text);
    properties.push({ label: "文本统计", value: `${stats.characters.toLocaleString("zh-CN")} 字符 · ${stats.lines} 行` });
  }
  if (sample.kind === "FileClipItem") {
    properties.push({ label: "文件数量", value: `${draft.filePaths.filter((path) => path.trim()).length} 个` });
  }
  if (sample.kind === "ImageClipItem") {
    if (sample.thumbnail) properties.push({ label: "尺寸", value: `${sample.thumbnail.width} × ${sample.thumbnail.height} px` });
    if (sample.imageFormat) properties.push({ label: "格式", value: sample.imageFormat });
    if (sample.imageBytes !== undefined) properties.push({ label: "大小", value: editorFormatBytes(sample.imageBytes) });
  }
  if (sample.kind === "FavoriteClipItem" && sample.children) properties.push({ label: "子项", value: `${sample.children.length} 项` });
  if (sample.actionName) properties.push({ label: "动作", value: sample.actionName });
  if (sample.sourceProcessName) properties.push({ label: "来源应用", value: sample.sourceProcessName });
  if (sample.createTime) properties.push({ label: "创建时间", value: editorFormatTime(sample.createTime), fullWidth: true });
  if (sample.sourceUrl) properties.push({ label: "来源页面", value: sample.sourceUrl, fullWidth: true });
  properties.push({ label: "条目 ID", value: sample.id, mono: true, fullWidth: true });
  return properties;
}

const SAMPLE_HTML = `<article><h2>让重要的内容，随手可用</h2><p>把常用文字、链接和文件放在一起，<strong>减少重复输入</strong>，让注意力回到手头的工作。</p><blockquote>清楚的层级，恰当的留白。编辑内容时，仍然看得见上下文。</blockquote><ul><li>保留 <strong>加粗</strong>、<em>斜体</em> 与段落</li><li>列表与链接都应清晰可读</li></ul><p><a href="https://example.com/clip">查看示例文档 ↗</a></p></article>`;

const QQ_IMAGE = `<svg xmlns="http://www.w3.org/2000/svg" width="480" height="160" viewBox="0 0 480 160"><rect width="480" height="160" rx="12" fill="#dee6ec"/><circle cx="366" cy="42" r="22" fill="#f7ce84"/><path d="M0 145L128 42 256 145Z" fill="#819f9d"/><path d="M150 160L308 55 480 160Z" fill="#b2c7b8"/><path d="M0 149Q128 119 245 145T480 140V160H0Z" fill="#668d94"/></svg>`;
export const EDITOR_QQ_IMAGE_URL = `data:image/svg+xml,${encodeURIComponent(QQ_IMAGE)}`;
const SAMPLE_QQ_PREVIEW = `<p>这张配色参考很适合新的编辑窗口。</p><p><img src="${EDITOR_QQ_IMAGE_URL}" alt="固定样例：山峰与日落配色" width="480" height="160"></p><p>图片与文字放在一起，<strong>切换条目时也保留内容结构。</strong></p>`;
const SAMPLE_QQ_XML = `<QQRichEditFormat>\n  <Info version="1001" />\n  <EditElement type="0" text="这张配色参考很适合新的编辑窗口。" />\n  <EditElement type="3" filepath="C:\\ClipFixture\\配色参考.png" />\n  <EditElement type="0" text="图片与文字放在一起，切换条目时也保留内容结构。" />\n</QQRichEditFormat>`;

function sample(id: string, kind: EditorSample["kind"], title: string, text: string, details: Partial<EditorSample> = {}): EditorSample {
  return {
    id, kind, title, text, filePaths: [], isTop: false, subIndex: 0,
    createTime: "2026-10-15T15:42:00Z", sourceProcessName: "", description: "编辑器专用固定设计样例", thumbnail: null,
    target: "history", html: "", qq: "", executeParam: "", stepData: "", command: "", linkUrl: "", linkTitle: "",
    previewHtml: textPreview(text), ...details
  };
}

/** Independent examples: never mutate the shared list fixture or request live clipboard data. */
export const EDITOR_EXTRA_SAMPLES: readonly EditorSample[] = [
  sample("editor-text", "TextClipItem", "会议纪要 · 编辑窗口", "今天确认的三个细节：\n\n1. 编辑窗吸附在剪贴板右侧，和主窗口等高。\n2. 切换条目时继续编辑，不打断浏览。\n3. 属性收进独立区域，把空间留给内容。\n\n下次检查：窄窗、长文字与中文输入。", { sourceProcessName: "notepad.exe" }),
  sample("editor-html", "HtmlClipItem", "剪贴板使用指南", "让重要的内容，随手可用\n把常用文字、链接和文件放在一起，减少重复输入，让注意力回到手头的工作。\n清楚的层级，恰当的留白。编辑内容时，仍然看得见上下文。\n保留加粗、斜体与段落\n列表与链接都应清晰可读\n查看示例文档", { html: SAMPLE_HTML, previewHtml: SAMPLE_HTML, sourceProcessName: "msedge.exe", sourceUrl: "https://example.com/clip/guide" }),
  sample("editor-qq", "QQRichTextItem", "设计讨论 · 图文记录", "这张配色参考很适合新的编辑窗口。\n图片与文字放在一起，切换条目时也保留内容结构。", { qq: SAMPLE_QQ_XML, previewHtml: SAMPLE_QQ_PREVIEW, sourceProcessName: "QQ.exe" }),
  sample("editor-image", "ImageClipItem", "配色与布局参考.png", "设计对齐缩略图", { sourceProcessName: "mspaint.exe", imageFormat: "PNG", imageBytes: 38912, thumbnail: { asset: "clip-main-thumbnail.png", label: "设计对齐缩略图", width: 320, height: 180 } }),
  sample("editor-files", "FileClipItem", "编辑窗设计资料", "编辑窗口说明.md\n配色参数.json\n右侧吸附布局参考.png", { sourceProcessName: "explorer.exe", filePaths: ["C:\\ClipFixture\\设计资料\\编辑窗口说明.md", "C:\\ClipFixture\\设计资料\\配色参数.json", "C:\\ClipFixture\\设计资料\\界面参考\\右侧吸附布局参考.png"] }),
  sample("editor-link", "LinkClipItem", "产品设计文档", "https://example.com/clip/design", { target: "favorite", linkTitle: "产品设计文档", linkUrl: "https://example.com/clip/design" }),
  sample("editor-command", "CmdClipItem", "打开示例资料目录", "explorer.exe C:\\ClipFixture\\设计资料", { target: "favorite", command: 'explorer.exe "C:\\ClipFixture\\设计资料"' }),
  sample("editor-action", "ActionClipItem", "整理当前内容", "示例 Quicker 动作", { target: "favorite", actionName: "整理当前内容", executeParam: '{\n  "output": "markdown",\n  "keepLineBreaks": true\n}' }),
  sample("editor-steps", "StepClipItem", "文本整理步骤", "读取文本 → 去除首尾空白 → 输出结果", { target: "favorite", stepData: '[\n  { "stepRunnerKey": "sys:trimtext", "inputParams": { "text": "{输入文本}" } }\n]' }),
  sample("editor-folder", "FavoriteClipItem", "常用资料", "", { target: "favorite", children: [{ name: "邮件签名", kind: "TextClipItem" }, { name: "产品设计文档", kind: "LinkClipItem" }, { name: "工作资料", kind: "FavoriteClipItem" }] }),
  sample("editor-unsupported", "UnknownClipItem", "其他格式 · 只读内容", '{\n  "kind": "UnknownClipItem",\n  "format": "application/x-clip-fixture",\n  "data": "原始样例载荷保留，仅支持修改标题"\n}'),
  sample("editor-history-command", "CmdClipItem", "历史命令 · 只读内容", 'explorer.exe "C:\\ClipFixture\\设计资料"', { target: "history", sourceProcessName: "Quicker.exe", command: 'explorer.exe "C:\\ClipFixture\\设计资料"' })
];
