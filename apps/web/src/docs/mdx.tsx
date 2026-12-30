import { Tab, Tabs } from "fumadocs-ui/components/tabs";
import { Card as FdCard } from "fumadocs-ui/components/card";
import defaultMdxComponents from "fumadocs-ui/mdx";
import type { MDXComponents } from "mdx/types";
import { type ComponentProps, Fragment, isValidElement, type ReactNode } from "react";

import { Callout } from "@/docs/Callout";
import { Details } from "@/docs/Details";
import { Env } from "@/docs/EnvSwitch";
import { Film } from "@/docs/Film";
import type { DocIconName } from "@/docs/iconNames";
import { docIcon } from "@/docs/icons";
import { LicenseDiagram } from "@/docs/LicenseDiagram";
import { Mark } from "@/docs/Marks";
import { Answer, Check, Questions } from "@/docs/QA";
import { Shot } from "@/docs/Shot";
import { ShotCarousel } from "@/docs/ShotCarousel";
import { Spec } from "@/docs/Spec";
import { Step, Steps } from "@/docs/Steps";
import { StylePreview } from "@/docs/StylePreview";
import { ExternalLink } from "@/ui/ExternalLink";

/** 枠線のないカード。左上にアイコン、左下に題名と説明を置く */
function Card({
  icon,
  ...props
}: Omit<ComponentProps<typeof FdCard>, "icon"> & { icon: DocIconName }) {
  return (
    <FdCard
      {...props}
      icon={docIcon(icon)}
      className="flex min-h-36 flex-col border-0 [&>div:first-child]:mb-auto [&>div:first-child]:border-0 [&>div:first-child]:bg-transparent [&>div:first-child]:p-0 [&>div:first-child]:shadow-none [&>div:first-child>svg]:size-6 [&>h3]:mt-4"
    />
  );
}

/** 外部へのリンクは新しいタブで開き、アイコンを付ける（`ExternalLink`） */
function A(props: ComponentProps<"a">) {
  if (/^(https?:)?\/\//.test(props.href ?? "")) {
    return <ExternalLink {...props} iconClass="mx-0.5 text-[0.85em]" />;
  }
  return <defaultMdxComponents.a {...props} />;
}

function textOf(node: ReactNode): string {
  if (typeof node === "string") return node;
  if (Array.isArray(node)) return node.map(textOf).join("");
  return isValidElement<{ children?: ReactNode }>(node) ? textOf(node.props.children) : "";
}

/** 表で最小幅を持たせる文章の長さ */
function Td(props: ComponentProps<"td">) {
  return <td {...props} data-long={textOf(props.children).length > 15 || undefined} />;
}

/** 空白を含む長い式（型の注記など）は、表の中でも空白で折り返す。`->` やハイフンでは割らない */
function Code({ children, ...props }: ComponentProps<"code">) {
  if (typeof children !== "string" || children.length <= 24 || !children.includes(" ")) {
    return <code {...props}>{children}</code>;
  }
  return (
    <code {...props} data-wrap>
      {children.split(" ").map((word, i) => (
        <Fragment key={i}>
          {i > 0 && " "}
          <span className="whitespace-nowrap">{word}</span>
        </Fragment>
      ))}
    </code>
  );
}

/** MDX の本文で、import せずに使える部品（見出し、リンク、表、コード、Callout、Details、Env、Spec、Steps、Tabs、LicenseDiagram、Shot、Film、Mark、ShotCarousel、Questions、Answer、Check など） */
export const mdxComponents = {
  ...defaultMdxComponents,
  a: A,
  Card,
  code: Code,
  td: Td,
  Callout,
  Details,
  Env,
  Spec,
  Step,
  Steps,
  StylePreview,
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
