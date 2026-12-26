import { Lightbulb } from "@phosphor-icons/react/dist/csr/Lightbulb";
import type { Node } from "fumadocs-core/page-tree";
import {
  Children,
  cloneElement,
  createContext,
  isValidElement,
  type ReactElement,
  type ReactNode,
  use,
} from "react";

/** Q&A のバッジ（Q は問い、A は答え）。形と色は styles.css の .docs-qa-badge */
export function QABadge({ kind }: { kind: "Q" | "A" }) {
  return <span className="docs-qa-badge" data-kind={kind} aria-hidden />;
}

/** ページの URL ごとの、目次と同じアイコン。DocsView がページツリーから作って渡す */
export const PageIcons = createContext(new Map<string, ReactNode>());

export function pageIcons(nodes: Node[]): Map<string, ReactNode> {
  return new Map(
    nodes.flatMap((node): [string, ReactNode][] => {
      if (node.type === "page") return [[node.url, node.icon]];
      if (node.type !== "folder") return [];
      return [...pageIcons(node.index ? [node.index, ...node.children] : node.children)];
    }),
  );
}

type Parent = ReactElement<{ children?: ReactNode; href?: string }>;

/**
 * Q&A の質問の一覧。中の箇条書き（Markdown のリスト）の点の代わりに、問いのバッジ（Q）を並べる。
 * 質問ではないページ（機能の説明など）へのリンクには、そのページのアイコンを置く
 */
export function Questions({ children }: { children: ReactNode }) {
  const icons = use(PageIcons);
  const withIcon = (item: ReactNode) => {
    if (!isValidElement(item)) return item;
    const link = (item as Parent).props.children;
    const href = isValidElement(link) ? (link as Parent).props.href?.split("#")[0] : undefined;
    // 質問のページ（support/<カテゴリー>/<質問>）は Q のまま
    if (!href || /\/docs\/support\/[^/]+\/[^/]+$/.test(href) || !icons.get(href)) return item;
    return cloneElement(
      item as Parent,
      undefined,
      <span className="docs-link-icon" aria-hidden>
        {icons.get(href)}
      </span>,
      link,
    );
  };
  return (
    <div className="docs-questions">
      {Children.map(children, (list) =>
        isValidElement(list)
          ? cloneElement(
              list as Parent,
              undefined,
              Children.map((list as Parent).props.children, withIcon),
            )
          : list,
      )}
    </div>
  );
}

/** Q&A の1問の答え。答えのバッジ（A）を横に置く。補足の説明もこの中に書く */
export function Answer({ children }: { children: ReactNode }) {
  return (
    <div className="docs-answer">
      <QABadge kind="A" />
      <div className="prose-no-margin min-w-0 flex-1">{children}</div>
    </div>
  );
}

/** 答えの下に並べる、確認事項や解決策の1つ。見出しの左に電球アイコンを置き、隣の項目と判別しやすくする */
export function Check({ title, children }: { title: ReactNode; children?: ReactNode }) {
  return (
    <section className="docs-check">
      <h3 className="flex items-start gap-2 text-neutral-text">
        <Lightbulb weight="duotone" aria-hidden className="docs-check-icon" />
        <span>{title}</span>
      </h3>
      <div className="prose-no-margin">{children}</div>
    </section>
  );
}
