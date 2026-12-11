import { clipApi, type FavorItemDto } from "../core/apiClient";
import {
  mapKindToCategory,
  parseFavoriteFileListPathsFromSummary,
  parseFavoriteLinkUrlFromSummary
} from "./favoritesItemUtils";

export type PanelItemClickAction = "Open" | "Copy" | "Paste";

export function normalizePanelItemClickAction(value: string | undefined): PanelItemClickAction {
  const key = (value ?? "Open").trim();
  if (key === "Copy" || key === "Paste") {
    return key;
  }
  return "Open";
}

/**
 * Shell-open file/link favorites locally (same APIs as FavoritesPage / clipboard inline paths).
 * Returns true when handled; false when caller should invoke on the host (actions, text, etc.).
 */
export async function tryOpenPanelFavoriteLocally(
  item: FavorItemDto,
  navigateFolder: (folderId: string) => void
): Promise<boolean> {
  if (item.isFolder) {
    navigateFolder(item.id);
    return true;
  }

  const category = mapKindToCategory(item);
  if (category === "file") {
    const paths = parseFavoriteFileListPathsFromSummary(item);
    if (paths.length > 0) {
      await clipApi.openShellPath(paths[0]);
      return true;
    }
    return false;
  }

  if (category === "link") {
    const url = parseFavoriteLinkUrlFromSummary(item);
    if (url) {
      await clipApi.openShellUri(url);
      return true;
    }
    return false;
  }

  return false;
}

/** Quicker actions/steps run via paste on the favorites page; match that for panel default Open. */
export function shouldRunPanelFavoriteViaPaste(item: FavorItemDto): boolean {
  if (item.isFolder) {
    return false;
  }
  const kind = (item.kind || "").toLowerCase();
  return kind.includes("quicker") || kind.includes("action") || kind.includes("step");
}
