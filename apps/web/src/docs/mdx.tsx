import defaultMdxComponents from "fumadocs-ui/mdx";
import type { MDXComponents } from "mdx/types";

import { Callout } from "@/docs/Callout";
import { LicenseDiagram } from "@/docs/LicenseDiagram";

/** MDX の本文で、import せずに使える部品（見出し、リンク、表、コード、Callout、Cards、LicenseDiagram など） */
export const mdxComponents = {
  ...defaultMdxComponents,
  Callout,
  LicenseDiagram,
} satisfies MDXComponents;
