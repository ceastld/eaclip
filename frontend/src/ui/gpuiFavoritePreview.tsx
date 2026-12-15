import { createContext, useContext, useState, type ReactNode } from "react";

export function openCloudFavoritesEditor(): void {
  window.open("https://alinko.cc/favorites", "_blank", "noopener,noreferrer");
}

export type FavoriteKind = "folder" | "text" | "image" | "file" | "link";
export type FavoriteHoverKey = "paste" | "copy" | "edit" | "delete";
type Display = { detailed: boolean; showTime: boolean; showCount: boolean; hover: FavoriteHoverKey[] };
export type FavoriteNode = { id: string; title: string; kind: FavoriteKind; text?: string; children?: FavoriteNode[]; updated: number };

const samples: FavoriteNode[] = [
  { id: "f-inbox", title: "收藏夹", kind: "folder", updated: 18, children: [] },
  {
    id: "f-common", title: "常用", kind: "folder", updated: 1, children: [
      { id: "f-work", title: "工作", kind: "folder", updated: 2, children: [
        { id: "t-sign", title: "邮件签名", kind: "text", text: "此致\n设计组 · 示例签名", updated: 3 },
        { id: "l-doc", title: "设计规范", kind: "link", text: "https://example.com/design/tokens", updated: 4 }
      ] },
      { id: "t-addr", title: "收货地址", kind: "text", text: "示例市示例区样例路 1 号", updated: 1 },
      { id: "l-home", title: "", kind: "link", text: "https://example.com/clip", updated: 5 },
      { id: "i-shot", title: "配色截图.png", kind: "image", updated: 6 },
      { id: "x-file", title: "", kind: "file", text: "D:\\示例\\界面对齐说明.txt", updated: 7 }
    ]
  },
  { id: "f-phrases", title: "常用语", kind: "folder", updated: 0, children: [
    { id: "f-everyday", title: "日常", kind: "folder", updated: 0, children: [
      { id: "confirm", title: "收到确认", kind: "text", text: "收到，谢谢！我确认后再回复你。", updated: 0 },
      { id: "later", title: "稍后联系", kind: "text", text: "我现在不太方便，晚一点联系你。", updated: 0 },
      { id: "thanks", title: "礼貌致谢", kind: "text", text: "谢谢你的帮助，辛苦了！", updated: 0 }
    ] },
    { id: "f-team", title: "工作", kind: "folder", updated: 0, children: [
      { id: "agenda", title: "会前提醒", kind: "text", text: "开会前请把想讨论的问题发给我，我一起整理到议程里。", updated: 0 },
      { id: "files", title: "发送资料", kind: "text", text: "资料已整理好，请查收附件。有需要补充的地方，随时告诉我。", updated: 0 },
      { id: "signature", title: "邮件落款", kind: "text", text: "祝工作顺利！\n产品设计组", updated: 0 }
    ] }
  ] },
  { id: "f-third", title: "第三方", kind: "folder", updated: 9, children: [
    { id: "t-cmd", title: "", kind: "text", text: "pwsh ./dev-cliphost-gpui.ps1 restart", updated: 9 }
  ] },
  { id: "t-hello", title: "", kind: "text", text: "你好，这是一条直接放在根目录的收藏文本。", updated: 12 }
];

export function label(node: FavoriteNode): string {
  return node.title || node.text?.trimStart().split("\n")[0] || "";
}

export function findFolder(nodes: FavoriteNode[], id: string): FavoriteNode | undefined {
  for (const node of nodes) {
    if (node.id === id) return node;
    const hit = node.children && findFolder(node.children, id);
    if (hit) return hit;
  }
  return undefined;
}

export function findParent(nodes: FavoriteNode[], id: string, parent = "root"): string | undefined {
  for (const node of nodes) {
    if (node.id === id) return parent;
    const hit = node.children && findParent(node.children, id, node.id);
    if (hit) return hit;
  }
  return undefined;
}

export function folderBranch(nodes: FavoriteNode[], folderId: string): string[] {
  const branch: string[] = [];
  for (let id: string | undefined = folderId; id && id !== "root"; id = findParent(nodes, id)) branch.push(id);
  return branch;
}

export function flatten(nodes: FavoriteNode[], path: string[] = []): { node: FavoriteNode; path: string[] }[] {
  return nodes.flatMap((node) => [{ node, path }, ...(node.children ? flatten(node.children, [...path, node.title]) : [])]);
}

export function favoriteFolders(nodes: FavoriteNode[]) {
  return flatten(nodes).filter(({ node }) => node.kind === "folder")
    .map(({ node, path }) => ({ id: node.id, path: [...path, node.title].join(" / ") }));
}

function insertText(nodes: FavoriteNode[], folderId: string, item: FavoriteNode): FavoriteNode[] {
  if (folderId === "root") return [item, ...nodes];
  return nodes.map((node) => {
    if (node.id === folderId) return { ...node, children: [item, ...(node.children ?? [])] };
    return node.children ? { ...node, children: insertText(node.children, folderId, item) } : node;
  });
}

function usePreviewState() {
  const [items, setItems] = useState(samples);
  const [display, setDisplay] = useState<Display>({ detailed: false, showTime: false, showCount: true, hover: ["paste", "edit", "delete"] });
  const [sourceId, setSource] = useState("f-phrases");
  const [folderId, setFolderId] = useState("f-phrases");
  function setSourceId(id: string) {
    setSource(id);
    setFolderId(id);
  }
  function addFavorite(folderId: string, kind: FavoriteKind, title: string, text: string) {
    const item: FavoriteNode = { id: crypto.randomUUID(), kind, title, text, updated: Date.now() };
    setItems((current) => insertText(current, folderId, item));
    return item.id;
  }
  function addText(folderId: string, title: string, text: string) {
    return addFavorite(folderId, "text", title, text);
  }
  function remove(nodes: FavoriteNode[], id: string): FavoriteNode[] {
    return nodes.filter((node) => node.id !== id).map((node) =>
      node.children ? { ...node, children: remove(node.children, id) } : node);
  }
  function updateFavorite(id: string, folder: string, title: string, text: string) {
    setItems((current) => {
      const item = findFolder(current, id);
      if (!item || item.kind === "folder") return current;
      const updated = { ...item, title, text, updated: Date.now() };
      if (findParent(current, id) !== folder) return insertText(remove(current, id), folder, updated);
      function replace(nodes: FavoriteNode[]): FavoriteNode[] {
        return nodes.map((node) => node.id === id ? updated : node.children ? { ...node, children: replace(node.children) } : node);
      }
      return replace(current);
    });
  }
  return { items, sourceId, setSourceId, folderId, setFolderId, addText, addFavorite, display, setDisplay,
    removeFavorite: (id: string) => setItems((current) => remove(current, id)), updateFavorite };
}

const FavoritesContext = createContext<ReturnType<typeof usePreviewState> | null>(null);

export function FavoritePreviewProvider({ children }: { children: ReactNode }) {
  const value = usePreviewState();
  return <FavoritesContext.Provider value={value}>{children}</FavoritesContext.Provider>;
}

export function useFavoritePreview() {
  const preview = useContext(FavoritesContext);
  if (!preview) throw new Error("Favorite preview requires the workbench provider");
  return preview;
}
