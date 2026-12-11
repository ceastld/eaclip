import { useEffect, useState, type MouseEvent } from "react";
import { NextIcon, type NextIconName } from "./GpuiAlignmentNextStage";
import { GpuiFavoriteTextEditor } from "./GpuiFavoriteTextEditor";
import { findFolder, findParent, label, useFavoritePreview, type FavoriteHoverKey, type FavoriteNode } from "./gpuiFavoritePreview";

export const FAVORITE_HOVER_KEYS: readonly [FavoriteHoverKey, string, NextIconName][] = [
  ["paste", "粘贴", "paste"], ["copy", "复制", "copy"], ["edit", "编辑", "edit"], ["delete", "删除", "delete"]
];
type Action = FavoriteHoverKey | "rename" | "move" | "open-file" | "reveal-file" | "reveal-folder";

export function useFavoriteRowActions(select: (id: string) => void) {
  const { items, display, removeFavorite } = useFavoritePreview();
  const [menu, setMenu] = useState<{ id: string; x: number; y: number }>();
  const [editing, setEditing] = useState<{ id: string; action: "edit" | "rename" | "move" }>();
  const [notice, setNotice] = useState("");
  const item = menu && findFolder(items, menu.id);
  const editItem = editing && findFolder(items, editing.id);
  useEffect(() => {
    if (!menu) return;
    const close = (event: KeyboardEvent) => { if (event.key === "Escape") setMenu(undefined); };
    window.addEventListener("keydown", close);
    return () => window.removeEventListener("keydown", close);
  }, [menu]);
  useEffect(() => {
    if (!notice) return;
    const timeout = window.setTimeout(() => setNotice(""), 1800);
    return () => window.clearTimeout(timeout);
  }, [notice]);

  function invoke(node: FavoriteNode, key: Action, text: string) {
    setMenu(undefined);
    if (key === "delete") removeFavorite(node.id);
    else if (key === "edit" || key === "rename" || key === "move") setEditing({ id: node.id, action: key });
    else setNotice(`${text} · ${label(node)}（预览）`);
  }
  function contextMenu(event: MouseEvent<HTMLElement>, node: FavoriteNode) {
    if (node.kind === "folder") return;
    event.preventDefault(); event.stopPropagation(); select(node.id);
    const bounds = event.currentTarget.closest<HTMLElement>("[data-gpui-alignment-stage]")!.getBoundingClientRect();
    setMenu({ id: node.id, x: Math.max(0, Math.min(event.clientX - bounds.left, bounds.width - 172)),
      y: Math.max(0, Math.min(event.clientY - bounds.top, bounds.height - (node.kind === "file" ? 290 : 206))) });
  }
  const commands: ReadonlyArray<readonly [Action, string, NextIconName]> = [
    ...FAVORITE_HOVER_KEYS, ["rename", "重命名", "edit"], ["move", "移动到…", "folder-open"],
    ...(item?.kind === "file" ? [
      ["reveal-file", "定位文件", "file"], ["reveal-folder", "定位文件夹", "folder-open"], ["open-file", "打开文件", "open-panel"]
    ] as const : [])
  ];
  return {
    contextMenu,
    toolbar: (node: FavoriteNode) => node.kind !== "folder" && display.hover.length > 0 &&
      <span className="fav-actions" onClick={(event) => event.stopPropagation()}>
        {FAVORITE_HOVER_KEYS.filter(([key]) => display.hover.includes(key)).map(([key, text, icon]) =>
          <button key={key} type="button" title={text} aria-label={text} onClick={() => invoke(node, key, text)}><NextIcon name={icon} /></button>)}
      </span>,
    overlays: <>
      {menu && item && <><div className="fav-menu-backdrop" onClick={() => setMenu(undefined)} onContextMenu={(event) => { event.preventDefault(); setMenu(undefined); }} />
        <div className="next-menu fav-item-menu" role="menu" style={{ left: menu.x, top: menu.y }}>
          {commands.map(([key, text, icon]) => <button key={key} role="menuitem" onClick={() => invoke(item, key, text)}>
            <NextIcon name={icon} />{text}</button>)}
        </div></>}
      {editing && editItem && <GpuiFavoriteTextEditor heading={{ edit: "编辑收藏", rename: "重命名", move: "移动到收藏夹" }[editing.action]}
        editing={editItem} field={editing.action === "edit" ? undefined : editing.action}
        initialFolder={findParent(items, editItem.id) ?? "root"} onClose={() => setEditing(undefined)}
        onSaved={(id) => { select(id); setEditing(undefined); }} />}
      {notice && <div className="fav-item-notice" role="status">{notice}</div>}
    </>
  };
}
