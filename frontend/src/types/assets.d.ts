declare module "*.mdx" {
  import type { ComponentType } from "react";
  /** MDX default export accepts MDX-specific props; use broad typing for strict TS compatibility. */
  const MdxComponent: ComponentType<Record<string, unknown>>;
  export default MdxComponent;
}
