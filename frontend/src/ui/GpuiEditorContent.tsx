import { lazy, Suspense, useMemo, useRef, useState, type ReactNode } from "react";
import { htmlToPlainText } from "../core/htmlToPlainText";
import { NextIcon } from "./GpuiAlignmentNextStage";
import { PanZoomImageViewer } from "./PanZoomImageViewer";
import {
  EDITOR_QQ_IMAGE_URL, editorFileName, editorPresentation, editorTextStats,
  type EditorDraft, type EditorSample
} from "./gpuiEditorSamples";
import "./GpuiEditorContent.css";

const HtmlRichEditor = lazy(async () => {
  const module = await import("./ClipItemHtmlRichEditor");
  return { default: module.ClipItemHtmlRichEditor };
});

export type GpuiEditorContentProps = {
  sample: EditorSample;
  draft: EditorDraft;
  onChange: (patch: Partial<EditorDraft>) => void;
  assetUrl: (path: string) => string;
};

type HtmlMode = "rich" | "source" | "text";
type QqMode = "rich" | "source";
type QqPart = { kind: "text" | "image" | "file" | "object"; text: string; path: string; index: number };

function ContentNote({ children }: { children: ReactNode }): JSX.Element {
  return <p className="gpui-editor-content-note">{children}</p>;
}

function TextStats({ value }: { value: string }): JSX.Element {
  const stats = editorTextStats(value);
  return <span className="gpui-editor-content-stats">{stats.characters.toLocaleString("zh-CN")} 字符 · {stats.lines} 行</span>;
}

function TextEditor({ label, value, onChange, mono = false, hint, readOnly = false }: {
  label: string; value: string; onChange?: (value: string) => void; mono?: boolean;
  hint?: string; readOnly?: boolean;
}): JSX.Element {
  return <div className={`gpui-editor-content-text${mono ? " gpui-editor-content-text-mono" : ""}`}>
    <label className="gpui-editor-content-field gpui-editor-content-field-grow">
      <span className="gpui-editor-content-field-head"><span>{label}</span><TextStats value={value} /></span>
      <textarea aria-label={label} value={value} onChange={(event) => onChange?.(event.target.value)}
        readOnly={readOnly} spellCheck={!mono} autoComplete="off" />
    </label>
    {hint && <ContentNote>{hint}</ContentNote>}
  </div>;
}

function HtmlContent({ sample, draft, onChange }: Omit<GpuiEditorContentProps, "assetUrl">): JSX.Element {
  const [mode, setMode] = useState<HtmlMode>("rich");
  const textConverted = !draft.html && !!sample.html;
  return <div className="gpui-editor-content-root gpui-editor-content-html">
    <div className="gpui-editor-content-tabs" role="group" aria-label="HTML 编辑方式">
      {([['rich', '可视化'], ['source', 'HTML 源码'], ['text', '纯文本']] as const).map(([value, label]) =>
        <button type="button" key={value} aria-pressed={mode === value}
          onClick={() => setMode(value)}>{label}</button>)}
    </div>
    {mode === "rich" ? <div className="gpui-editor-content-rich" role="group" aria-label="HTML 可视化编辑器">
      <Suspense fallback={<div className="gpui-editor-content-rich-placeholder" aria-busy="true" />}>
        <HtmlRichEditor documentKey={sample.id} value={draft.html}
          onChange={(html) => onChange({ html, text: htmlToPlainText(html) })} />
      </Suspense>
    </div> : mode === "source" ? <TextEditor label="HTML 源码" value={draft.html} mono
      onChange={(html) => onChange({ html, text: htmlToPlainText(html) })} />
      : <TextEditor label="纯文本内容" value={draft.text}
        onChange={(text) => onChange({ text, html: "" })}
        hint={textConverted ? "本条目将保存为纯文本。" : "修改纯文本后，将不再保留 HTML 格式与来源页面。"} />}
  </div>;
}

/** XML is parsed as data. Paths and markup from an edited payload are never loaded into the page. */
function parseQqParts(xml: string): { parts: QqPart[]; error: string } {
  if (!xml.trim()) return { parts: [], error: "此条目没有图文载荷。" };
  const document = new DOMParser().parseFromString(xml, "application/xml");
  if (document.getElementsByTagName("parsererror").length) {
    return { parts: [], error: "XML 格式不完整，请在「XML 源码」中检查。" };
  }
  const root = document.documentElement;
  const wechat = root.tagName === "WeChatRichEditFormat" || root.tagName === "WeWorkRichEditFormat";
  const elements = Array.from(root.children).filter((element) => element.tagName === "EditElement");
  if (!elements.length) return { parts: [], error: "此载荷暂不支持图文编辑，可在「XML 源码」中查看。" };
  return {
    parts: elements.map((element, index): QqPart => {
      const type = element.getAttribute("type");
      const path = element.getAttribute("filepath") || element.getAttribute("path") || "";
      if (type === "0") return { kind: "text", text: element.getAttribute("text") ?? element.textContent ?? "", path: "", index };
      return { kind: type === (wechat ? "1" : "3") ? "image" : type === (wechat ? "3" : "4") ? "file" : "object", text: "", path, index };
    }), error: ""
  };
}

function replaceQqText(xml: string, index: number, text: string): string {
  const document = new DOMParser().parseFromString(xml, "application/xml");
  const element = Array.from(document.documentElement.children).filter((child) => child.tagName === "EditElement")[index];
  if (!element || element.getAttribute("type") !== "0") return xml;
  if (element.hasAttribute("text")) element.setAttribute("text", text);
  else element.textContent = text;
  return new XMLSerializer().serializeToString(document);
}

function QqContent({ sample, draft, onChange }: Omit<GpuiEditorContentProps, "assetUrl">): JSX.Element {
  const [mode, setMode] = useState<QqMode>("rich");
  const parsed = useMemo(() => parseQqParts(draft.qq), [draft.qq]);
  const updateXml = (qq: string) => {
    const result = parseQqParts(qq);
    onChange({ qq, ...(!result.error ? { text: result.parts.filter((part) => part.kind === "text").map((part) => part.text).join("\n") } : {}) });
  };
  return <div className="gpui-editor-content-root gpui-editor-content-qq">
    <div className="gpui-editor-content-tabs" role="group" aria-label="图文编辑方式">
      <button type="button" aria-pressed={mode === "rich"} onClick={() => setMode("rich")}>图文</button>
      <button type="button" aria-pressed={mode === "source"} onClick={() => setMode("source")}>XML 源码</button>
    </div>
    {mode === "source" ? <TextEditor label="XML 源码" value={draft.qq} mono onChange={updateXml} />
      : <div className="gpui-editor-content-im-document" aria-label="图文内容">
        {parsed.error ? <div className="gpui-editor-content-empty"><NextIcon name="code" size={24} /><p>{parsed.error}</p>
          <button type="button" onClick={() => setMode("source")}>查看 XML 源码</button></div>
          : parsed.parts.map((part) => part.kind === "text" ?
            <label className="gpui-editor-content-im-text" key={part.index}>
              <span>文字 {parsed.parts.filter((other) => other.kind === "text" && other.index <= part.index).length}</span>
              <textarea aria-label={`图文文字 ${parsed.parts.filter((other) => other.kind === "text" && other.index <= part.index).length}`} value={part.text} rows={Math.max(2, Math.min(5, part.text.split("\n").length + 1))}
                onChange={(event) => updateXml(replaceQqText(draft.qq, part.index, event.target.value))} />
            </label>
            : <figure className="gpui-editor-content-im-object" key={part.index}>
              {part.kind === "image" && sample.id === "editor-qq" && part.path === "C:\\ClipFixture\\配色参考.png"
                ? <img src={EDITOR_QQ_IMAGE_URL} alt="固定样例：山峰与日落配色" draggable={false} />
                : <div className="gpui-editor-content-object-placeholder"><NextIcon name={part.kind === "image" ? "image" : "file"} size={24} /></div>}
              <figcaption><span><NextIcon name={part.kind === "image" ? "image" : "file"} />
                {part.path ? editorFileName(part.path) : "保留的图文对象"}</span><small>只读引用</small></figcaption>
            </figure>)}
      </div>}
    {mode === "rich" && !parsed.error && <ContentNote>文字可直接编辑；图片与文件引用保留原样。</ContentNote>}
  </div>;
}

function FileContent({ draft, onChange }: Pick<GpuiEditorContentProps, "draft" | "onChange">): JSX.Element {
  const [bulkOpen, setBulkOpen] = useState(false);
  const [bulk, setBulk] = useState("");
  const inputs = useRef(new Map<number, HTMLInputElement>());
  const updatePath = (index: number, value: string) => onChange({ filePaths: draft.filePaths.map((path, at) => at === index ? value : path) });
  const movePath = (index: number, direction: number) => {
    const target = index + direction;
    if (target < 0 || target >= draft.filePaths.length) return;
    const paths = [...draft.filePaths];
    [paths[index], paths[target]] = [paths[target], paths[index]];
    onChange({ filePaths: paths });
    requestAnimationFrame(() => inputs.current.get(target)?.focus());
  };
  const addPath = () => {
    onChange({ filePaths: [...draft.filePaths, ""] });
    requestAnimationFrame(() => inputs.current.get(draft.filePaths.length)?.focus());
  };
  const addBulk = () => {
    const paths = [...draft.filePaths];
    const seen = new Set(paths.map((path) => path.trim().toLocaleLowerCase()));
    for (const path of bulk.split(/\r\n|\r|\n/).map((value) => value.trim()).filter(Boolean)) {
      if (!seen.has(path.toLocaleLowerCase())) { seen.add(path.toLocaleLowerCase()); paths.push(path); }
    }
    onChange({ filePaths: paths });
    setBulk("");
    setBulkOpen(false);
  };
  return <div className="gpui-editor-content-root gpui-editor-content-files">
    <div className="gpui-editor-content-toolbar">
      <span className="gpui-editor-content-section-label">文件路径 <small>{draft.filePaths.filter((path) => path.trim()).length} 项</small></span>
      <div className="gpui-editor-content-toolbar-actions">
        <button type="button" title="按文件名排序" aria-label="按文件名排序" disabled={draft.filePaths.length < 2}
          onClick={() => onChange({ filePaths: [...draft.filePaths].sort((left, right) => editorFileName(left).localeCompare(editorFileName(right), "zh-CN", { sensitivity: "base" })) })}><NextIcon name="sort" /></button>
        <button type="button" aria-pressed={bulkOpen} onClick={() => setBulkOpen((open) => !open)}>批量输入</button>
        <button type="button" onClick={addPath}><NextIcon name="plus" />添加</button>
      </div>
    </div>
    {bulkOpen ? <div className="gpui-editor-content-bulk">
      <label className="gpui-editor-content-field gpui-editor-content-field-grow"><span>批量添加路径</span>
        <textarea aria-label="批量添加路径" value={bulk} onChange={(event) => setBulk(event.target.value)} spellCheck={false}
          placeholder={'每行一条路径，例如：\nC:\\资料\\说明.md\nD:\\图片\\参考.png'} /></label>
      <div className="gpui-editor-content-toolbar"><ContentNote>每行一条，重复路径会自动跳过。</ContentNote>
        <button type="button" disabled={!bulk.trim()} onClick={addBulk}>添加到列表</button></div>
    </div> : <div className="gpui-editor-content-file-list">
      {draft.filePaths.length === 0 ? <div className="gpui-editor-content-empty"><NextIcon name="file" size={26} /><p>尚未添加文件路径</p>
        <button type="button" onClick={addPath}>添加路径</button></div> : draft.filePaths.map((path, index) =>
        <div className="gpui-editor-content-file-row" key={index}>
          <div className="gpui-editor-content-file-head"><NextIcon name="file" /><strong title={path}>{editorFileName(path) || "新路径"}</strong>
            <div className="gpui-editor-content-file-actions">
              <button type="button" aria-label={`上移路径 ${index + 1}`} title="上移 · Alt+↑" disabled={index === 0} onClick={() => movePath(index, -1)}>↑</button>
              <button type="button" aria-label={`下移路径 ${index + 1}`} title="下移 · Alt+↓" disabled={index === draft.filePaths.length - 1} onClick={() => movePath(index, 1)}>↓</button>
              <button type="button" className="gpui-editor-content-remove" aria-label={`移除路径 ${index + 1}`} title="移除路径"
                onClick={() => onChange({ filePaths: draft.filePaths.filter((_, at) => at !== index) })}><NextIcon name="close" /></button>
            </div>
          </div>
          <label className="gpui-editor-content-file-path"><span className="gpui-editor-content-sr-only">路径 {index + 1}</span>
            <input ref={(element) => { if (element) inputs.current.set(index, element); else inputs.current.delete(index); }}
              value={path} onChange={(event) => updatePath(index, event.target.value)} title={path} placeholder="输入完整文件路径" spellCheck={false}
              onKeyDown={(event) => { if (event.altKey && (event.key === "ArrowUp" || event.key === "ArrowDown")) {
                event.preventDefault(); movePath(index, event.key === "ArrowUp" ? -1 : 1);
              } }} />
          </label>
        </div>)}
    </div>}
    <ContentNote>修改或移除路径只影响本条记录，不会移动或删除文件。</ContentNote>
  </div>;
}

function ImageContent({ sample, assetUrl }: Pick<GpuiEditorContentProps, "sample" | "assetUrl">): JSX.Element {
  return <div className="gpui-editor-content-root gpui-editor-content-image">
    {sample.thumbnail ? <PanZoomImageViewer src={assetUrl(sample.thumbnail.asset)} alt={sample.thumbnail.label}
      toolbarAriaLabel="图片预览控制" hintText={null} />
      : <div className="gpui-editor-content-empty"><NextIcon name="image" size={28} /><p>图片无法读取，原始内容仍会保留。</p></div>}
    <ContentNote>滚轮缩放，拖动查看，双击适配。图片仅支持修改标题。</ContentNote>
  </div>;
}

function StepSummary({ value }: { value: string }): JSX.Element {
  let count: number | undefined;
  try {
    const parsed: unknown = JSON.parse(value);
    if (Array.isArray(parsed)) count = parsed.length;
  } catch { /* A partial source draft should remain editable. */ }
  return <div className="gpui-editor-content-reference"><span className="gpui-editor-content-reference-icon"><NextIcon name="list" /></span>
    <div><strong>{count !== undefined ? `${count} 个步骤` : "步骤数据"}</strong><span>编辑下方数据，保留步骤原有结构</span></div></div>;
}

function ContentForSample(props: GpuiEditorContentProps): JSX.Element {
  const { sample, draft, onChange } = props;
  const presentation = editorPresentation(sample);
  const editable = (field: keyof EditorDraft) => presentation.editableFields.includes(field);
  switch (presentation.mode) {
    case "text": return <TextEditor label="文本内容" value={draft.text} onChange={(text) => onChange({ text })} />;
    case "html": return <HtmlContent {...props} />;
    case "qq": return <QqContent {...props} />;
    case "files": return <FileContent {...props} />;
    case "image": return <ImageContent {...props} />;
    case "link": return editable("linkUrl") ? <div className="gpui-editor-content-root gpui-editor-content-link">
      <label className="gpui-editor-content-field"><span>URL</span><input aria-label="URL" type="url" value={draft.linkUrl}
        onChange={(event) => onChange({ linkUrl: event.target.value })} placeholder="https://" spellCheck={false} /></label>
      <ContentNote>上方标题用作链接名称。</ContentNote>
    </div> : <ReadOnlyContent sample={sample} />;
    case "command": return editable("command") ? <TextEditor label="命令" value={draft.command} mono
      onChange={(command) => onChange({ command })} /> : <ReadOnlyContent sample={sample} />;
    case "action": return editable("executeParam") ? <div className="gpui-editor-content-root gpui-editor-content-action">
      <div className="gpui-editor-content-reference"><span className="gpui-editor-content-reference-icon"><NextIcon name="play" /></span>
        <div><strong>{sample.actionName || "Quicker 动作"}</strong><span>动作引用</span></div><small>只读</small></div>
      <TextEditor label="运行参数" value={draft.executeParam} mono onChange={(executeParam) => onChange({ executeParam })} />
    </div> : <ReadOnlyContent sample={sample} />;
    case "steps": return editable("stepData") ? <div className="gpui-editor-content-root gpui-editor-content-steps">
      <StepSummary value={draft.stepData} /><TextEditor label="步骤数据" value={draft.stepData} mono onChange={(stepData) => onChange({ stepData })} />
    </div> : <ReadOnlyContent sample={sample} />;
    case "folder": return <div className="gpui-editor-content-root gpui-editor-content-folder">
      <div className="gpui-editor-content-toolbar"><span className="gpui-editor-content-section-label">收藏夹内容</span><span className="gpui-editor-content-stats">{sample.children?.length ?? 0} 项</span></div>
      <div className="gpui-editor-content-folder-list">{sample.children?.length ? sample.children.map((child, index) =>
        <div className="gpui-editor-content-folder-item" key={`${index}-${child.name}`}><NextIcon name={child.kind === "FavoriteClipItem" ? "folder-closed" : child.kind === "LinkClipItem" ? "link" : child.kind === "ImageClipItem" ? "image" : "text"} />
          <span>{child.name}</span><small>只读</small></div>)
        : <div className="gpui-editor-content-empty"><NextIcon name="folder-open" size={28} /><p>收藏夹为空</p></div>}</div>
      <ContentNote>此处可修改收藏夹标题；内容顺序请在收藏列表中整理。</ContentNote>
    </div>;
    default: return <ReadOnlyContent sample={sample} />;
  }
}

function ReadOnlyContent({ sample }: { sample: EditorSample }): JSX.Element {
  return <div className="gpui-editor-content-root gpui-editor-content-readonly">
    <ContentNote>此类型当前仅支持修改标题。</ContentNote>
    <div className="gpui-editor-content-field-head"><span>原始信息</span><small>只读</small></div>
    <pre>{JSON.stringify({ id: sample.id, kind: sample.kind, text: sample.text }, null, 2)}</pre>
  </div>;
}

/** Design-only controls; every change remains in the parent stage's fixture draft. */
export function GpuiEditorContent(props: GpuiEditorContentProps): JSX.Element {
  return <div className="gpui-editor-content-host"><ContentForSample key={props.sample.id} {...props} /></div>;
}
