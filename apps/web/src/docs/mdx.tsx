import { Tab, Tabs } from "fumadocs-ui/components/tabs";
import defaultMdxComponents from "fumadocs-ui/mdx";
import type { MDXComponents } from "mdx/types";

import { Callout } from "@/docs/Callout";
import { Film } from "@/docs/Film";
import { LicenseDiagram } from "@/docs/LicenseDiagram";
import { Mark } from "@/docs/Marks";
import { Shot } from "@/docs/Shot";
import { ShotCarousel } from "@/docs/ShotCarousel";

/** MDX の本文で、import せずに使える部品（見出し、リンク、表、コード、Callout、Cards、Tabs、LicenseDiagram、Shot、Film、Mark、ShotCarousel など） */
export const mdxComponents = {
  ...defaultMdxComponents,
  Callout,
  Tab,
  Tabs,
  LicenseDiagram,
  Shot,
  Film,
  Mark,
  ShotCarousel,
} satisfies MDXComponents;
