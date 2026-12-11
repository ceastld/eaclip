import { NextIcon } from "./GpuiAlignmentNextStage";
import { label, type FavoriteNode } from "./gpuiFavoritePreview";
import "./GpuiAlignmentHistoryList.css";
import "./GpuiFavoriteContent.css";

const thumbnail = new URL("../../../ui-design/assets/clip-main-thumbnail.png", import.meta.url).href;

export function GpuiFavoriteContent({ node, detailed }: { node: FavoriteNode; detailed: boolean }) {
  const primary = label(node);
  const secondary = detailed && node.kind !== "folder" && node.kind !== "image"
    && node.kind !== "file" && node.text !== primary ? node.text : "";
  return <span className="gpui-favorite-content" data-detailed={detailed}>
    {node.kind === "image" ? <img className="gpui-standard-thumbnail" src={thumbnail}
      alt={node.title || "图片收藏"} title={node.title} draggable={false} />
      : node.kind === "file" ? <span className="gpui-standard-files">
        {(node.text ?? node.title).split(/\r?\n/).filter(Boolean).map((path) =>
          <span key={path} className="gpui-standard-file" title={path}>
            <NextIcon name="file" size={14} /><span>{path.split(/[\\/]/).pop()}</span>
          </span>)}
      </span>
      : <span className={`gpui-standard-text${node.kind === "link" ? " is-link" : ""}`}>{primary}</span>}
    {secondary && <span className="gpui-favorite-secondary">{secondary}</span>}
  </span>;
}
