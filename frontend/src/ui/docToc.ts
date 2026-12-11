import type { ReactNode } from "react";
import { isValidElement } from "react";

export type DocTocItem = {
  id: string;
  level: 1 | 2 | 3 | 4;
  title: string;
};

export type InstructionDocMeta = {
  id: string;
  title: string;
};

export function headingTextContent(node: ReactNode): string {
  if (node == null || typeof node === "boolean") {
    return "";
  }
  if (typeof node === "string" || typeof node === "number") {
    return String(node);
  }
  if (Array.isArray(node)) {
    return node.map(headingTextContent).join("");
  }
  if (isValidElement(node)) {
    return headingTextContent(node.props.children);
  }
  return "";
}

export function slugifyDocHeading(docId: string, title: string, usedIds: Set<string>): string {
  const normalized = title
    .trim()
    .toLowerCase()
    .replace(/\s+/g, "-")
    .replace(/[^\p{L}\p{N}-]/gu, "")
    .slice(0, 48);
  const base = normalized.length > 0 ? normalized : "section";
  let slug = `${docId}--${base}`;
  let suffix = 2;
  while (usedIds.has(slug)) {
    slug = `${docId}--${base}-${suffix}`;
    suffix += 1;
  }
  usedIds.add(slug);
  return slug;
}

export function buildDocTocFromArticles(
  root: HTMLElement,
  docs: InstructionDocMeta[]
): DocTocItem[] {
  const items: DocTocItem[] = [];
  for (const doc of docs) {
    const article = root.querySelector<HTMLElement>(`#doc-${doc.id}`);
    if (!article) {
      continue;
    }

    items.push({
      id: `doc-${doc.id}`,
      level: 1,
      title: doc.title
    });

    for (const heading of article.querySelectorAll<HTMLElement>("h2, h3, h4")) {
      const title = heading.textContent?.trim() ?? "";
      if (!title) {
        continue;
      }
      const level = Number.parseInt(heading.tagName.slice(1), 10);
      if (level !== 2 && level !== 3 && level !== 4) {
        continue;
      }
      if (!heading.id) {
        continue;
      }
      items.push({
        id: heading.id,
        level: level as 2 | 3 | 4,
        title
      });
    }
  }
  return items;
}

export function findActiveDocTocId(root: HTMLElement, items: DocTocItem[], markerOffsetPx = 72): string {
  if (items.length === 0) {
    return "";
  }

  const marker = root.getBoundingClientRect().top + markerOffsetPx;
  let active = items[0].id;
  for (const item of items) {
    const el = document.getElementById(item.id);
    if (!el) {
      continue;
    }
    if (el.getBoundingClientRect().top <= marker) {
      active = item.id;
    } else {
      break;
    }
  }
  return active;
}

export function scrollDocContainerToHeading(root: HTMLElement, id: string, offsetPx = 12): void {
  const el = document.getElementById(id);
  if (!el) {
    return;
  }
  const delta = el.getBoundingClientRect().top - root.getBoundingClientRect().top;
  root.scrollTo({
    top: Math.max(0, root.scrollTop + delta - offsetPx),
    behavior: "smooth"
  });
}
