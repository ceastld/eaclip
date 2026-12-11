import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ComponentType, type MouseEvent } from "react";
import { MDXProvider } from "@mdx-js/react";
import AboutDoc from "../docs/about.mdx";
import ClipUsageDoc from "../docs/clipboard-usage.mdx";
import CommandDoc from "../docs/commands.mdx";
import SoftwareInfoDoc from "../docs/software-info.mdx";
import { DocArticleScope } from "./DocArticleScope";
import { docMdxComponents } from "./docMdxComponents";
import {
  buildDocTocFromArticles,
  findActiveDocTocId,
  scrollDocContainerToHeading,
  type DocTocItem
} from "./docToc";

const instructionDocs: Array<{ id: string; title: string; Content: ComponentType<Record<string, unknown>> }> = [
  { id: "clip-usage", title: "剪贴板使用说明", Content: ClipUsageDoc },
  { id: "commands", title: "命令调用", Content: CommandDoc },
  { id: "software-info", title: "软件信息", Content: SoftwareInfoDoc },
  { id: "about", title: "关于与作者", Content: AboutDoc }
];

export function DocsPage(): JSX.Element {
  const contentRef = useRef<HTMLElement | null>(null);
  const lockedTocIdRef = useRef<string | null>(null);
  const scrollSyncTimerRef = useRef<number | null>(null);
  const [tocItems, setTocItems] = useState<DocTocItem[]>([]);
  const [activeTocId, setActiveTocId] = useState<string>(`doc-${instructionDocs[0]?.id ?? ""}`);

  const setActiveTocIdIfChanged = useCallback((next: string): void => {
    setActiveTocId((prev) => (prev === next ? prev : next));
  }, []);

  const rebuildToc = useCallback(() => {
    const root = contentRef.current;
    if (!root) {
      return;
    }
    const items = buildDocTocFromArticles(root, instructionDocs);
    setTocItems(items);
    if (items.length > 0) {
      setActiveTocId((prev) => (items.some((x) => x.id === prev) ? prev : items[0].id));
    }
  }, []);

  useLayoutEffect(() => {
    rebuildToc();
  }, [rebuildToc]);

  useEffect(() => {
    const root = contentRef.current;
    if (!root || tocItems.length === 0) {
      return;
    }

    const flushActiveFromScroll = (): void => {
      scrollSyncTimerRef.current = null;
      lockedTocIdRef.current = null;
      setActiveTocIdIfChanged(findActiveDocTocId(root, tocItems));
    };

    const scheduleActiveSync = (): void => {
      if (scrollSyncTimerRef.current != null) {
        window.clearTimeout(scrollSyncTimerRef.current);
      }
      scrollSyncTimerRef.current = window.setTimeout(flushActiveFromScroll, 120);
    };

    const syncActive = (): void => {
      const pinned = lockedTocIdRef.current;
      if (pinned != null) {
        setActiveTocIdIfChanged(pinned);
      }
      scheduleActiveSync();
    };

    syncActive();
    root.addEventListener("scroll", syncActive, { passive: true });
    window.addEventListener("resize", syncActive);

    return () => {
      root.removeEventListener("scroll", syncActive);
      window.removeEventListener("resize", syncActive);
      if (scrollSyncTimerRef.current != null) {
        window.clearTimeout(scrollSyncTimerRef.current);
      }
    };
  }, [tocItems, setActiveTocIdIfChanged]);

  const onTocClick = useCallback(
    (event: MouseEvent<HTMLAnchorElement>, id: string): void => {
      event.preventDefault();
      const root = contentRef.current;
      if (!root) {
        return;
      }
      lockedTocIdRef.current = id;
      setActiveTocIdIfChanged(id);
      scrollDocContainerToHeading(root, id);
    },
    [setActiveTocIdIfChanged]
  );

  return (
    <div className="app settings-page docs-page settings-page--main-embed">
      <aside className="settings-sidebar docs-sidebar">
        <div className="docs-toc-title">目录</div>
        <nav className="docs-toc-nav" aria-label="文档目录">
          {tocItems.map((item) => (
            <a
              key={item.id}
              className={`docs-toc-link docs-toc-link--l${item.level} ${activeTocId === item.id ? "is-active" : ""}`}
              href={`#${item.id}`}
              onClick={(event) => onTocClick(event, item.id)}
            >
              {item.title}
            </a>
          ))}
        </nav>
      </aside>

      <main ref={contentRef} className="docs-content">
        <MDXProvider components={docMdxComponents}>
          <div className="settings-docs-list">
            {instructionDocs.map((doc) => (
              <article key={doc.id} id={`doc-${doc.id}`} className="settings-doc-card">
                <DocArticleScope docId={doc.id}>
                  <div className="markdown-content doc-mdx">
                    <doc.Content components={docMdxComponents} />
                  </div>
                </DocArticleScope>
              </article>
            ))}
          </div>
        </MDXProvider>
      </main>
    </div>
  );
}
