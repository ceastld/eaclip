import { useRef, useState } from "react";
import { NextIcon } from "./GpuiAlignmentNextStage";
import { useFavoriteRowActions } from "./GpuiFavoriteRowActions";
import { GpuiFavoriteTextEditor } from "./GpuiFavoriteTextEditor";
import { GpuiFavoriteContent } from "./GpuiFavoriteContent";
import { favoriteFolders, findFolder, flatten, openCloudFavoritesEditor, useFavoritePreview } from "./gpuiFavoritePreview";
import "./GpuiPhraseColumn.css";
import { LAN_DESIGN_CLIP_MIME } from "./GpuiAlignmentLanStage";
import type { GpuiAlignmentHistoryListProps } from "./GpuiAlignmentHistoryList";

export function GpuiPhraseColumn({ visible, query, dragged, onDropComplete }: {
  visible: boolean; query: string;
  dragged?: GpuiAlignmentHistoryListProps["items"][number]; onDropComplete: () => void;
}): JSX.Element | null {
  const { items, sourceId, folderId, setFolderId, addFavorite } = useFavoritePreview();
  const [selectedId, setSelectedId] = useState("");
  const actions = useFavoriteRowActions(setSelectedId);
  const [adding, setAdding] = useState(false);
  const list = useRef<HTMLDivElement>(null);
  const source = findFolder(items, sourceId);
  if (!visible || !source) return null;
  const folders = (source.children ?? []).filter((node) => node.kind === "folder");
  const active = folders.find((node) => node.id === folderId);
  const needle = query.normalize("NFKC").trim().toLowerCase();
  const rows = flatten(active ? active.children ?? [] : items).map(({ node }) => node).filter((node) =>
    node.kind !== "folder" && (!needle || [node.title, node.text].some((text) =>
      text?.normalize("NFKC").toLowerCase().includes(needle))));
  if (!active) rows.sort((a, b) => b.updated - a.updated);
  const selection = rows.some((node) => node.id === selectedId) ? selectedId : rows[0]?.id;
  const target = active ?? source;
  const dropPath = dragged && favoriteFolders(items).find((folder) => folder.id === target.id)?.path;

  return <aside className="gpui-phrase-column" aria-label="收藏">
    <div className="next-toolbar gpui-phrase-toolbar">
      <button type="button" className="next-more gpui-phrase-star" title="全部收藏" aria-label="全部收藏"
        aria-pressed={!active} onClick={() => { setFolderId(""); list.current?.scrollTo({ top: 0 }); }}><NextIcon name="star" /></button>
      <div className="gpui-phrase-folders" role="group" aria-label="收藏分类">
        {folders.map((node) => <button key={node.id} type="button"
          className={`next-chip${node === active ? " is-active" : ""}`} aria-pressed={node === active}
          onClick={() => { setFolderId(node.id); list.current?.scrollTo({ top: 0 }); }}>{node.title}</button>)}
      </div>
      <button type="button" className="next-more" aria-label="打开云端编辑器" title="打开云端编辑器"
        onClick={openCloudFavoritesEditor}><NextIcon name="cloud" /></button>
      <button type="button" className="next-more" aria-label="添加文本收藏" title="添加文本收藏"
        aria-haspopup="dialog" onClick={() => setAdding(true)}><NextIcon name="plus" size={14} /></button>
    </div>
    <div className="gpui-phrase-body"><div ref={list} className="gpui-phrase-scroll gpui-standard-list">
      {rows.map((node) => <div className="gpui-phrase-item" key={node.id} onContextMenu={(event) => actions.contextMenu(event, node)}>
        <button data-favorite-id={node.id} type="button" className={`gpui-phrase-row gpui-standard-row${node.id === selection ? " is-selected" : ""}`}
        aria-pressed={node.id === selection} onClick={() => setSelectedId(node.id)}>
        <GpuiFavoriteContent node={node} detailed />
      </button>{actions.toolbar(node)}</div>)}
      {!rows.length && <p className="gpui-align-empty">{needle ? "没有匹配的收藏" : "暂无收藏"}</p>}
    </div>
    {dragged && <div className="gpui-phrase-drop" onDragOver={(event) => {
      if (!event.dataTransfer.types.includes(LAN_DESIGN_CLIP_MIME)) return;
      event.preventDefault(); event.dataTransfer.dropEffect = "copy"; event.currentTarget.dataset.over = "true";
    }} onDragLeave={(event) => { delete event.currentTarget.dataset.over; }}
      onDrop={(event) => {
        event.preventDefault();
        if (event.dataTransfer.getData(LAN_DESIGN_CLIP_MIME) !== dragged.id) return;
        const kind = dragged.kind === "ImageClipItem" ? "image" : dragged.kind === "FileClipItem" ? "file" : "text";
        const id = addFavorite(target.id, kind, dragged.title || dragged.thumbnail?.label || "", dragged.text);
        setSelectedId(id); onDropComplete();
        requestAnimationFrame(() => list.current?.querySelector(`[data-favorite-id="${id}"]`)?.scrollIntoView({ block: "nearest" }));
      }}><span><NextIcon name="star" size={14} />松开以收藏到「{dropPath}」</span></div>}</div>
    <footer className="next-footer">{rows.length} 条</footer>
    {actions.overlays}
    {adding && <GpuiFavoriteTextEditor heading="添加文本收藏" initialFolder={active?.id ?? source.id} withinFolder={source.id}
      onClose={() => setAdding(false)} onSaved={(id, target) => {
        setAdding(false); setSelectedId(id);
        if (active) setFolderId(folders.find((node) => findFolder([node], target))?.id ?? source.id);
        requestAnimationFrame(() => list.current?.querySelector(`[data-favorite-id="${id}"]`)?.scrollIntoView({ block: "nearest" }));
      }} />}
  </aside>;
}
