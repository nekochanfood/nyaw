import { Tab, Tabs } from "fumadocs-ui/components/tabs";
import defaultMdxComponents from "fumadocs-ui/mdx";
import type { MDXComponents } from "mdx/types";

import { Callout } from "@/docs/Callout";
import { Details } from "@/docs/Details";
import { Env } from "@/docs/EnvSwitch";
import { Film } from "@/docs/Film";
import { LicenseDiagram } from "@/docs/LicenseDiagram";
import { Mark } from "@/docs/Marks";
import { Answer, Check, Questions } from "@/docs/QA";
import { Shot } from "@/docs/Shot";
import { ShotCarousel } from "@/docs/ShotCarousel";
import { Spec } from "@/docs/Spec";
import { Step, Steps } from "@/docs/Steps";

/** MDX の本文で、import せずに使える部品（見出し、リンク、表、コード、Callout、Details、Env、Spec、Steps、Tabs、LicenseDiagram、Shot、Film、Mark、ShotCarousel、Questions、Answer、Check など） */
export const mdxComponents = {
  ...defaultMdxComponents,
  Callout,
  Details,
  Env,
  Spec,
  Step,
  Steps,
  Tab,
  Tabs,
  LicenseDiagram,
  Shot,
  Film,
  Mark,
  ShotCarousel,
  Questions,
  Answer,
  Check,
} satisfies MDXComponents;
