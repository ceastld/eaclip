import { useState } from "react";
import { clipApi } from "../core/apiClient";
import { isLocalImageFilePath } from "../core/localImagePath";
import { IconControl } from "./IconControl";

type ClipListFileChipIconProps = {
  path: string;
  exists: boolean;
  size?: number;
  onThumbLoaded?: (path: string, width: number, height: number) => void;
};

/** File chip leading icon; uses a small thumbnail when the path is a readable local image. */
export function ClipListFileChipIcon({
  path,
  exists,
  size = 16,
  onThumbLoaded
}: ClipListFileChipIconProps): JSX.Element {
  const [thumbFailed, setThumbFailed] = useState(false);
  const showThumb = exists && isLocalImageFilePath(path) && !thumbFailed;
  if (showThumb) {
    return (
      <img
        className="item-file-chip-thumb"
        src={clipApi.localImageUrl(path)}
        alt=""
        loading="lazy"
        decoding="async"
        draggable={false}
        onLoad={(event) => {
          const img = event.currentTarget;
          if (img.naturalWidth > 0 && img.naturalHeight > 0) {
            onThumbLoaded?.(path, img.naturalWidth, img.naturalHeight);
          }
        }}
        onError={() => setThumbFailed(true)}
      />
    );
  }
  return <IconControl file={path} size={size} />;
}
