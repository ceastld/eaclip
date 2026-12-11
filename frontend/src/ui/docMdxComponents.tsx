import type { ComponentPropsWithoutRef } from "react";
import { DocHeading, DocHeading1 } from "./DocArticleScope";
import { DocPreBlock } from "./DocPreBlock";

function DocTable(props: ComponentPropsWithoutRef<"table">): JSX.Element {
  return (
    <div className="doc-table-wrap">
      <table {...props} />
    </div>
  );
}

function DocTh(props: ComponentPropsWithoutRef<"th">): JSX.Element {
  return <th scope="col" {...props} />;
}

export const docMdxComponents = {
  pre: DocPreBlock,
  table: DocTable,
  th: DocTh,
  h1: DocHeading1,
  h2: (props: ComponentPropsWithoutRef<"h2">) => <DocHeading level={2} {...props} />,
  h3: (props: ComponentPropsWithoutRef<"h3">) => <DocHeading level={3} {...props} />,
  h4: (props: ComponentPropsWithoutRef<"h4">) => <DocHeading level={4} {...props} />
};

export type DocMdxComponents = typeof docMdxComponents;
