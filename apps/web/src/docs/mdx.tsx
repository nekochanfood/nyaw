import defaultMdxComponents from "fumadocs-ui/mdx";
import type { MDXComponents } from "mdx/types";

import { Callout } from "@/docs/Callout";

/** MDX の本文で、import せずに使える部品（見出し、リンク、表、コード、Callout、Cards など） */
export const mdxComponents = { ...defaultMdxComponents, Callout } satisfies MDXComponents;
