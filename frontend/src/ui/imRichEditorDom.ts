import { clipApi } from "../core/apiClient";
import type { ImRichSegmentDto } from "../core/imRichTypes";
import { IM_RICH_MIXED_PREVIEW_IMAGE_MAX_HEIGHT_PX } from "../core/imRichTypes";
import { isLocalImageFilePath } from "../core/localImagePath";
import { fileNameFromPath } from "./clipLikeEditorShared";

/** Zero-width space — caret anchor after inline non-editable atoms. */
export const IM_RICH_EDITOR_ZWSP = "\u200B";

export const IM_RICH_SEGMENT_ATTR = "data-im-segment";
export const IM_RICH_PATH_ATTR = "data-im-path";
export const IM_RICH_TEXT_ATTR = "data-im-text";

function isImAtomNode(node: Node | null): node is HTMLElement {
  return node instanceof HTMLElement && typeof node.dataset.imSegment === "string";
}

function appendTextWithLineBreaks(root: HTMLElement, text: string): void {
  const parts = text.split(/\r?\n/u);
  parts.forEach((part, index) => {
    if (part) {
      root.appendChild(document.createTextNode(part));
    }
    if (index < parts.length - 1) {
      root.appendChild(document.createElement("br"));
    }
  });
}

function createImageAtom(path: string): HTMLElement {
  const wrap = document.createElement("span");
  wrap.className = "im-rich-editor-atom im-rich-editor-atom--image";
  wrap.contentEditable = "false";
  wrap.dataset.imSegment = "image";
  wrap.dataset.imPath = path;

  const trimmed = path.trim();
  if (trimmed && isLocalImageFilePath(trimmed)) {
    const img = document.createElement("img");
    img.className = "im-rich-editor-atom-image";
    img.src = clipApi.localImageUrl(trimmed);
    img.alt = "";
    img.draggable = false;
    img.style.maxHeight = `${IM_RICH_MIXED_PREVIEW_IMAGE_MAX_HEIGHT_PX}px`;
    wrap.appendChild(img);
  } else {
    wrap.classList.add("im-rich-editor-atom--missing");
    wrap.textContent = "[图片不可用]";
  }
  return wrap;
}

function createFileAtom(path: string): HTMLElement {
  const wrap = document.createElement("span");
  wrap.className = "im-rich-editor-atom im-rich-editor-atom--file";
  wrap.contentEditable = "false";
  wrap.dataset.imSegment = "file";
  wrap.dataset.imPath = path;
  wrap.title = path;
  wrap.textContent = fileNameFromPath(path) || "[文件]";
  return wrap;
}

function createPlaceholderAtom(text: string): HTMLElement {
  const wrap = document.createElement("span");
  wrap.className = "im-rich-editor-atom im-rich-editor-atom--placeholder";
  wrap.contentEditable = "false";
  wrap.dataset.imSegment = "placeholder";
  wrap.dataset.imText = text;
  wrap.textContent = text || "[表情]";
  return wrap;
}

function appendAtom(root: HTMLElement, atom: HTMLElement): void {
  root.appendChild(atom);
  root.appendChild(document.createTextNode(IM_RICH_EDITOR_ZWSP));
}

/** Build contenteditable DOM from IM rich segments. */
export function populateImRichEditorDom(root: HTMLElement, segments: readonly ImRichSegmentDto[]): void {
  root.replaceChildren();
  for (const segment of segments) {
    switch (segment.kind) {
      case "image":
        appendAtom(root, createImageAtom(segment.path ?? ""));
        break;
      case "file":
        appendAtom(root, createFileAtom(segment.path ?? ""));
        break;
      case "placeholder":
        appendAtom(root, createPlaceholderAtom(segment.text ?? "[表情]"));
        break;
      default:
        appendTextWithLineBreaks(root, segment.text ?? "");
        break;
    }
  }
}

function flushTextBuffer(buffer: string, segments: ImRichSegmentDto[]): void {
  if (!buffer) {
    return;
  }
  segments.push({ kind: "text", text: buffer });
}

/** Parse contenteditable DOM back into IM rich segments. */
export function parseImRichEditorDom(root: HTMLElement): ImRichSegmentDto[] {
  const segments: ImRichSegmentDto[] = [];
  let textBuffer = "";

  const walk = (node: Node): void => {
    if (node.nodeType === Node.TEXT_NODE) {
      const raw = node.textContent ?? "";
      const cleaned = raw.split(IM_RICH_EDITOR_ZWSP).join("");
      if (cleaned) {
        textBuffer += cleaned;
      }
      return;
    }

    if (node.nodeType !== Node.ELEMENT_NODE) {
      return;
    }

    const element = node as HTMLElement;
    const kind = element.dataset.imSegment;
    if (kind === "image" || kind === "file" || kind === "placeholder") {
      flushTextBuffer(textBuffer, segments);
      textBuffer = "";
      if (kind === "image") {
        segments.push({ kind: "image", path: element.dataset.imPath ?? null });
      } else if (kind === "file") {
        segments.push({ kind: "file", path: element.dataset.imPath ?? null });
      } else {
        segments.push({
          kind: "placeholder",
          text: element.dataset.imText ?? element.textContent ?? "[表情]"
        });
      }
      return;
    }

    const tag = element.tagName;
    if (tag === "BR") {
      textBuffer += "\n";
      return;
    }

    const blockLike = tag === "DIV" || tag === "P";
    for (const child of element.childNodes) {
      walk(child);
    }
    if (blockLike && element !== root) {
      textBuffer += "\n";
    }
  };

  for (const child of root.childNodes) {
    walk(child);
  }
  flushTextBuffer(textBuffer, segments);
  return segments;
}

function removeZwspNeighbors(atom: HTMLElement): void {
  const prev = atom.previousSibling;
  if (prev?.nodeType === Node.TEXT_NODE && prev.textContent === IM_RICH_EDITOR_ZWSP) {
    prev.remove();
  }
  const next = atom.nextSibling;
  if (next?.nodeType === Node.TEXT_NODE && next.textContent === IM_RICH_EDITOR_ZWSP) {
    next.remove();
  }
}

function placeCaretAfter(node: Node | null, root: HTMLElement): void {
  const sel = window.getSelection();
  if (!sel) {
    return;
  }
  const range = document.createRange();
  if (!node) {
    range.setStart(root, 0);
  } else if (node.nodeType === Node.TEXT_NODE) {
    range.setStart(node, (node.textContent ?? "").length);
  } else {
    const parent = node.parentNode ?? root;
    const index = Array.from(parent.childNodes).indexOf(node as ChildNode);
    range.setStart(parent, index + 1);
  }
  range.collapse(true);
  sel.removeAllRanges();
  sel.addRange(range);
}

/** Remove inline image/file/placeholder atom when Backspace/Delete is pressed beside it. */
export function deleteAdjacentImRichAtom(
  root: HTMLElement,
  range: Range,
  key: "Backspace" | "Delete"
): boolean {
  if (!range.collapsed) {
    return false;
  }

  const direction = key === "Backspace" ? "before" : "after";
  const atom = findAdjacentImRichAtom(range, direction);
  if (!atom || atom.parentElement !== root) {
    return false;
  }

  removeZwspNeighbors(atom);
  const before = atom.previousSibling;
  atom.remove();
  placeCaretAfter(before, root);
  return true;
}

function findAdjacentImRichAtom(range: Range, direction: "before" | "after"): HTMLElement | null {
  const { startContainer, startOffset } = range;

  if (startContainer.nodeType === Node.TEXT_NODE) {
    const textNode = startContainer as Text;
    const text = textNode.textContent ?? "";
    if (direction === "before") {
      if (startOffset === 0 && isImAtomNode(textNode.previousSibling)) {
        return textNode.previousSibling;
      }
      if (startOffset <= 1 && text.split(IM_RICH_EDITOR_ZWSP).join("").length === 0 && isImAtomNode(textNode.previousSibling)) {
        return textNode.previousSibling;
      }
    } else if (startOffset >= text.length && isImAtomNode(textNode.nextSibling)) {
      return textNode.nextSibling;
    }
    return null;
  }

  if (startContainer.nodeType !== Node.ELEMENT_NODE) {
    return null;
  }

  const element = startContainer as HTMLElement;
  if (direction === "before" && startOffset > 0) {
    const candidate = element.childNodes[startOffset - 1];
    if (isImAtomNode(candidate)) {
      return candidate;
    }
    if (candidate?.nodeType === Node.TEXT_NODE) {
      const t = candidate.textContent ?? "";
      if (t.split(IM_RICH_EDITOR_ZWSP).join("").length === 0 && startOffset > 1) {
        const before = element.childNodes[startOffset - 2];
        if (isImAtomNode(before)) {
          return before;
        }
      }
    }
  }

  if (direction === "after" && startOffset < element.childNodes.length) {
    const candidate = element.childNodes[startOffset];
    if (isImAtomNode(candidate)) {
      return candidate;
    }
  }

  return null;
}

export function serializeImRichSegments(segments: readonly ImRichSegmentDto[]): string {
  return JSON.stringify(
    segments.map((segment) => ({
      kind: segment.kind,
      text: segment.text ?? null,
      path: segment.path ?? null
    }))
  );
}
