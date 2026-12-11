import type { PanelMoveRequest, PanelNavEntryDto, PanelReorderRequest } from "./apiClient";
import { findNavEntryById, isNavTreeDescendant, PANEL_NAV_ROOT_FOLDER_ID } from "./panelNavTreeUtils";
export type PanelNavDropZone = "before" | "after" | "into";

export type PanelNavDropTarget = {
  targetId: string;
  zone: PanelNavDropZone;
};

export interface NavParentContext {
  parentId: string;
  siblingIds: string[];
}

/** Row hit zones: top/bottom quarter = sibling insert, middle = move into folder. */
export function resolvePanelNavDropZone(rowRect: DOMRect, clientY: number): PanelNavDropZone {
  const height = Math.max(rowRect.height, 1);
  const ratio = (clientY - rowRect.top) / height;
  if (ratio < 0.25) {
    return "before";
  }
  if (ratio > 0.75) {
    return "after";
  }
  return "into";
}

export function findNavParentContext(
  entries: PanelNavEntryDto[],
  folderId: string,
  options: { showPanelHomeNav: boolean; panelRootId: string }
): NavParentContext | null {
  const { showPanelHomeNav, panelRootId } = options;

  if (showPanelHomeNav) {
    const topSiblingIds = entries.map((entry) => entry.favorItemId);
    if (topSiblingIds.includes(folderId)) {
      return { parentId: panelRootId, siblingIds: topSiblingIds };
    }
  }

  const walk = (list: PanelNavEntryDto[], parentId: string): NavParentContext | null => {
    const siblingIds = list.map((entry) => entry.favorItemId);
    for (const entry of list) {
      if (entry.favorItemId === folderId) {
        return { parentId, siblingIds };
      }
      const children = entry.children ?? [];
      if (children.length > 0) {
        const found = walk(children, entry.favorItemId);
        if (found) {
          return found;
        }
      }
    }
    return null;
  };

  if (showPanelHomeNav) {
    return walk(entries, panelRootId);
  }

  return walk(entries, PANEL_NAV_ROOT_FOLDER_ID);
}

export function isValidPanelNavDrop(
  entries: PanelNavEntryDto[],
  sourceId: string,
  targetId: string,
  zone: PanelNavDropZone
): boolean {
  if (!sourceId || !targetId || sourceId === targetId) {
    return false;
  }

  if (isNavTreeDescendant(entries, sourceId, targetId)) {
    return false;
  }

  // Into: target must be a real nav folder entry (reject home synthetic / unknown ids).
  if (zone === "into") {
    return findNavEntryById(entries, targetId) != null;
  }

  return true;
}

export async function applyPanelNavDrop(params: {
  sourceId: string;
  target: PanelNavDropTarget;
  entries: PanelNavEntryDto[];
  showPanelHomeNav: boolean;
  panelRootId: string;
  reorderPanelChildren: (payload: PanelReorderRequest) => Promise<void>;
  movePanelChild: (payload: PanelMoveRequest) => Promise<void>;
}): Promise<void> {
  const { sourceId, target, entries, showPanelHomeNav, panelRootId } = params;
  const { targetId, zone } = target;

  if (zone === "into") {
    await params.movePanelChild({ itemId: sourceId, targetFolderId: targetId });
    return;
  }

  if (showPanelHomeNav && targetId === panelRootId) {
    const childIds = entries.map((entry) => entry.favorItemId);
    if (zone === "before") {
      const beforeItemId = childIds[0];
      if (!beforeItemId || beforeItemId === sourceId) {
        return;
      }
      await params.movePanelChild({
        itemId: sourceId,
        targetFolderId: panelRootId,
        beforeItemId
      });
      return;
    }

    await params.movePanelChild({ itemId: sourceId, targetFolderId: panelRootId });
    return;
  }

  const context = findNavParentContext(entries, targetId, { showPanelHomeNav, panelRootId });
  if (!context) {
    return;
  }

  const { parentId, siblingIds } = context;
  if (siblingIds.includes(sourceId)) {
    const order = siblingIds.filter((id) => id !== sourceId);
    let index = order.indexOf(targetId);
    if (index < 0) {
      return;
    }
    if (zone === "after") {
      index += 1;
    }
    order.splice(index, 0, sourceId);
    await params.reorderPanelChildren({ folderId: parentId, orderedChildIds: order });
    return;
  }

  if (zone === "before") {
    await params.movePanelChild({
      itemId: sourceId,
      targetFolderId: parentId,
      beforeItemId: targetId
    });
    return;
  }

  const targetIndex = siblingIds.indexOf(targetId);
  const beforeItemId =
    targetIndex >= 0 && targetIndex + 1 < siblingIds.length ? siblingIds[targetIndex + 1] : null;
  await params.movePanelChild({
    itemId: sourceId,
    targetFolderId: parentId,
    beforeItemId
  });
}

function cloneNavEntries(entries: PanelNavEntryDto[]): PanelNavEntryDto[] {
  return entries.map((entry) => ({
    ...entry,
    children: entry.children?.length ? cloneNavEntries(entry.children) : entry.children
  }));
}

function extractNavEntry(
  entries: PanelNavEntryDto[],
  id: string
): { entries: PanelNavEntryDto[]; entry: PanelNavEntryDto | null } {
  let extracted: PanelNavEntryDto | null = null;
  const next = entries.flatMap((entry) => {
    if (entry.favorItemId === id) {
      extracted = entry;
      return [];
    }

    const children = entry.children ?? [];
    if (children.length === 0) {
      return [entry];
    }

    const nested = extractNavEntry(children, id);
    if (!nested.entry) {
      return [entry];
    }

    extracted = nested.entry;
    return [{ ...entry, children: nested.entries }];
  });

  return { entries: next, entry: extracted };
}

function getSiblingEntriesAtParent(
  entries: PanelNavEntryDto[],
  parentId: string,
  showPanelHomeNav: boolean,
  panelRootId: string
): PanelNavEntryDto[] | null {
  if (showPanelHomeNav && parentId === panelRootId) {
    return entries;
  }

  if (!showPanelHomeNav && parentId === PANEL_NAV_ROOT_FOLDER_ID) {
    return entries;
  }

  const parent = findNavEntryById(entries, parentId);
  return parent ? (parent.children ?? []) : null;
}

function setChildrenAtParent(
  entries: PanelNavEntryDto[],
  parentId: string,
  children: PanelNavEntryDto[],
  showPanelHomeNav: boolean,
  panelRootId: string
): PanelNavEntryDto[] {
  if (
    (showPanelHomeNav && parentId === panelRootId) ||
    (!showPanelHomeNav && parentId === PANEL_NAV_ROOT_FOLDER_ID)
  ) {
    return children;
  }

  return entries.map((entry) => {
    if (entry.favorItemId === parentId) {
      return { ...entry, children };
    }

    const kids = entry.children ?? [];
    if (kids.length === 0) {
      return entry;
    }

    const nextKids = setChildrenAtParent(kids, parentId, children, showPanelHomeNav, panelRootId);
    return nextKids === kids ? entry : { ...entry, children: nextKids };
  });
}

function insertNavEntryAsChild(
  entries: PanelNavEntryDto[],
  parentId: string,
  entry: PanelNavEntryDto
): PanelNavEntryDto[] {
  return entries.map((node) => {
    if (node.favorItemId === parentId) {
      return { ...node, children: [...(node.children ?? []), entry] };
    }

    const children = node.children ?? [];
    if (children.length === 0) {
      return node;
    }

    const nextChildren = insertNavEntryAsChild(children, parentId, entry);
    return nextChildren === children ? node : { ...node, children: nextChildren };
  });
}

function orderNavEntriesByIds(
  availableEntries: PanelNavEntryDto[],
  orderedIds: string[]
): PanelNavEntryDto[] {
  const map = new Map(availableEntries.map((entry) => [entry.favorItemId, entry]));
  const ordered: PanelNavEntryDto[] = [];
  for (const id of orderedIds) {
    const entry = map.get(id);
    if (entry) {
      ordered.push(entry);
    }
  }
  return ordered;
}

/** Apply a nav drop to a cloned tree for optimistic UI updates. */
export function computePanelNavEntriesAfterDrop(params: {
  entries: PanelNavEntryDto[];
  sourceId: string;
  target: PanelNavDropTarget;
  showPanelHomeNav: boolean;
  panelRootId: string;
}): PanelNavEntryDto[] | null {
  const { entries, sourceId, target, showPanelHomeNav, panelRootId } = params;
  const { targetId, zone } = target;

  let tree = cloneNavEntries(entries);
  const extracted = extractNavEntry(tree, sourceId);
  if (!extracted.entry) {
    return null;
  }

  tree = extracted.entries;
  const sourceEntry = extracted.entry;

  if (zone === "into") {
    return insertNavEntryAsChild(tree, targetId, sourceEntry);
  }

  if (showPanelHomeNav && targetId === panelRootId) {
    return zone === "before" ? [sourceEntry, ...tree] : [...tree, sourceEntry];
  }

  const context = findNavParentContext(entries, targetId, { showPanelHomeNav, panelRootId });
  if (!context) {
    return null;
  }

  const { parentId, siblingIds } = context;
  const siblingEntries = getSiblingEntriesAtParent(tree, parentId, showPanelHomeNav, panelRootId);
  if (!siblingEntries) {
    return null;
  }

  const availableEntries = [...siblingEntries, sourceEntry];

  if (siblingIds.includes(sourceId)) {
    const order = siblingIds.filter((id) => id !== sourceId);
    let index = order.indexOf(targetId);
    if (index < 0) {
      return null;
    }
    if (zone === "after") {
      index += 1;
    }
    order.splice(index, 0, sourceId);
    return setChildrenAtParent(
      tree,
      parentId,
      orderNavEntriesByIds(availableEntries, order),
      showPanelHomeNav,
      panelRootId
    );
  }

  const remainingSiblings = siblingEntries;
  let index = remainingSiblings.findIndex((entry) => entry.favorItemId === targetId);
  if (index < 0) {
    return null;
  }
  if (zone === "after") {
    index += 1;
  }

  const nextSiblings = [
    ...remainingSiblings.slice(0, index),
    sourceEntry,
    ...remainingSiblings.slice(index)
  ];
  return setChildrenAtParent(tree, parentId, nextSiblings, showPanelHomeNav, panelRootId);
}