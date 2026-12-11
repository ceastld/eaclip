import { createContext, useContext, useMemo, useRef, type ComponentPropsWithoutRef, type ReactNode } from "react";
import { headingTextContent, slugifyDocHeading } from "./docToc";

const DocArticleIdContext = createContext<string>("");

export function useDocArticleId(): string {
  return useContext(DocArticleIdContext);
}

type DocArticleScopeProps = {
  docId: string;
  children: ReactNode;
};

export function DocArticleScope({ docId, children }: DocArticleScopeProps): JSX.Element {
  return <DocArticleIdContext.Provider value={docId}>{children}</DocArticleIdContext.Provider>;
}

type DocHeadingProps = {
  level: 2 | 3 | 4;
  children?: ReactNode;
} & Omit<React.ComponentPropsWithoutRef<"h2">, "children">;

const slugIdsByDoc = new Map<string, Set<string>>();

function getSlugIdSet(docId: string): Set<string> {
  let set = slugIdsByDoc.get(docId);
  if (!set) {
    set = new Set<string>();
    slugIdsByDoc.set(docId, set);
  }
  return set;
}

export function DocHeading({ level, children, className, ...rest }: DocHeadingProps): JSX.Element {
  const docId = useDocArticleId();
  const text = useMemo(() => headingTextContent(children).trim(), [children]);
  const idRef = useRef<string | null>(null);
  if (idRef.current == null && docId && text) {
    idRef.current = slugifyDocHeading(docId, text, getSlugIdSet(docId));
  }

  const Tag = `h${level}` as "h2" | "h3" | "h4";
  const mergedClassName = ["doc-heading", `doc-heading--h${level}`, className].filter(Boolean).join(" ");

  return (
    <Tag id={idRef.current ?? undefined} className={mergedClassName} {...rest}>
      {children}
    </Tag>
  );
}

export function DocHeading1({
  children,
  className,
  ...rest
}: ComponentPropsWithoutRef<"h1">): JSX.Element {
  const mergedClassName = ["doc-heading", "doc-heading--h1", className].filter(Boolean).join(" ");
  return (
    <h1 className={mergedClassName} {...rest}>
      {children}
    </h1>
  );
}

/** Reset per-doc slug tracking when hot-reloading docs in dev. */
export function resetDocHeadingSlugIds(): void {
  slugIdsByDoc.clear();
}
