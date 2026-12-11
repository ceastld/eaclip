import { useId, useLayoutEffect, useRef, useState } from "react";
import { favoriteFolders, findFolder, useFavoritePreview, type FavoriteNode } from "./gpuiFavoritePreview";
import { NextIcon } from "./GpuiAlignmentNextStage";
import "./GpuiFavoriteTextEditor.css";

export function GpuiFavoriteTextEditor({ heading, initialFolder, withinFolder, editing, field, onClose, onSaved }: {
  heading: string; initialFolder: string; withinFolder?: string;
  editing?: FavoriteNode; field?: "rename" | "move";
  onClose: () => void; onSaved: (id: string, folderId: string) => void;
}) {
  const { items, addText, updateFavorite } = useFavoritePreview();
  const [body, setBody] = useState(editing?.text ?? "");
  const [title, setTitle] = useState(editing?.title ?? "");
  const [target, setTarget] = useState(initialFolder);
  const dialog = useRef<HTMLDialogElement>(null);
  const textField = useRef<HTMLTextAreaElement>(null);
  const headingId = useId();
  const scope = withinFolder && findFolder(items, withinFolder);
  const allowed = scope && new Set(favoriteFolders([scope]).map((entry) => entry.id));
  const destinations = [{ id: "root", path: "全部收藏" }, ...favoriteFolders(items)]
    .filter(({ id }) => !allowed || allowed.has(id));

  useLayoutEffect(() => {
    const element = dialog.current!;
    const stage = element.closest<HTMLElement>("[data-gpui-alignment-stage]")!;
    const position = () => {
      const box = stage.getBoundingClientRect();
      const left = Math.max(0, box.left), right = Math.min(innerWidth, box.right);
      const top = Math.max(0, box.top), bottom = Math.min(innerHeight, box.bottom);
      Object.assign(element.style, { left: `${(left + right) / 2}px`, top: `${(top + bottom) / 2}px`,
        width: `${Math.min(392, Math.max(1, right - left - 24))}px`, maxHeight: `${Math.max(1, bottom - top - 24)}px` });
    };
    position();
    element.showModal();
    (textField.current ?? element.querySelector<HTMLElement>(".gpui-favorite-editor-fields input, .gpui-favorite-editor-fields select"))?.focus();
    const observer = new ResizeObserver(position);
    observer.observe(stage);
    window.addEventListener("resize", position);
    window.addEventListener("scroll", position, true);
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", position);
      window.removeEventListener("scroll", position, true);
      element.close();
    };
  }, []);

  return <dialog className="gpui-favorite-editor" ref={dialog} aria-labelledby={headingId}
    onCancel={(event) => { event.preventDefault(); onClose(); }}>
    <form onSubmit={(event) => {
      event.preventDefault();
      if (editing) {
        updateFavorite(editing.id, target, title.trim(), body);
        onSaved(editing.id, target);
      } else if (body.trim()) onSaved(addText(target, title.trim(), body), target);
    }} onKeyDown={(event) => {
      if (event.key === "Escape") event.stopPropagation();
      if (event.nativeEvent.isComposing) return;
      if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
        event.preventDefault(); event.currentTarget.requestSubmit();
      }
    }}>
      <header><span className="gpui-favorite-editor-mark"><NextIcon name="star" size={17} /></span>
        <h2 id={headingId}>{heading}</h2>
        <button type="button" className="next-more" aria-label="关闭编辑框" onClick={onClose}><NextIcon name="close" size={14} /></button>
      </header>
      <div className="gpui-favorite-editor-fields">
        {!field && (!editing || editing.kind === "text" || editing.kind === "link") && <label>正文<textarea ref={textField} value={body} rows={4}
          placeholder="输入或粘贴要收藏的文字…" onChange={(event) => setBody(event.target.value)} /></label>}
        {field !== "move" && <label><span>标题 <small>选填</small></span><input value={title}
          placeholder="默认使用正文首行" onChange={(event) => setTitle(event.target.value)} /></label>}
        {field !== "rename" && <label>保存到<span className="gpui-favorite-destination"><NextIcon name="folder-closed" size={15} />
          <select value={target} onChange={(event) => setTarget(event.target.value)}>
            {destinations.map(({ id, path }) => <option key={id} value={id}>{path}</option>)}
          </select></span></label>}
      </div>
      <footer><button type="button" onClick={onClose}>取消</button>
        <button type="submit" disabled={!editing && !body.trim()}>{editing ? "保存" : "保存到收藏"}</button></footer>
    </form>
  </dialog>;
}
