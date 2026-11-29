import { findPath, type Node } from "fumadocs-core/page-tree";
import { useFumadocsLoader } from "fumadocs-core/source/client";
import { DocsLayout } from "fumadocs-ui/layouts/docs";
import { DocsBody, DocsDescription, DocsPage, DocsTitle } from "fumadocs-ui/layouts/docs/page";
import { RootProvider } from "fumadocs-ui/provider/tanstack";
import { use } from "react";

import { docs } from "@/docs/collection";
import { DocsBar } from "@/docs/DocsBar";
import { DocsSidebar } from "@/docs/DocsNav";
import { DocsToc } from "@/docs/DocsToc";
import type { getDocsPage } from "@/docs/getDocsPage";
import { mdxComponents } from "@/docs/mdx";
import { outlineHeadings } from "@/docs/tocProgress";
import { docsTranslations } from "@/docs/translations";
import { useReadingPosition } from "@/docs/useReadingPosition";
import { useLocale } from "@/i18n/index";

/**
 * ドキュメントのページ。左に目次、中央に本文、右にページ内の見出しを並べる。fumadocs-ui からは本文の
 * 配置と部品を使い、目次、見出しの一覧、狭い画面の帯はサイトの部品にする。ヘッダー、テーマ、言語の
 * 切り替えはサイトのものを使うので、fumadocs-ui の同じ機能は止める。サイトの枠に合わせる指定は
 * styles.css の「ドキュメント」の節にある
 */
export function DocsView({ data }: { data: Awaited<ReturnType<typeof getDocsPage>> }) {
  const locale = useLocale();
  const { path, slugs, pageTree } = useFumadocsLoader(data);
  const url = ["", locale, "docs", ...slugs].join("/");
  return (
    <RootProvider
      search={{ enabled: false }}
      theme={{ enabled: false }}
      i18n={{ locale, translations: docsTranslations(locale) }}
    >
      <DocsLayout
        tree={pageTree}
        nav={{ enabled: false }}
        themeSwitch={{ enabled: false }}
        searchToggle={{ enabled: false }}
        i18n={false}
        sidebar={{ enabled: false }}
      >
        <DocsSidebar nodes={pageTree.children} url={url} />
        {/* ページを移ったら作り直す。前のページの見出しの状態を残さない */}
        <Article key={path} path={path} nodes={pageTree.children} url={url} />
      </DocsLayout>
    </RootProvider>
  );
}

function Article({ path, nodes, url }: { path: string; nodes: Node[]; url: string }) {
  const page = docs.getPage(path);
  // path はサーバーが同じコレクションから返すので、見つからないのは配信中の版が入れ替わった場合に限る
  if (!page) throw new Error(`missing docs page: ${path}`);
  const { toc } = use(page.load());
  const MDX = page.body;
  const headings = outlineHeadings(toc);
  const reading = useReadingPosition(headings.map((heading) => heading.id));
  // ページのあるカテゴリのうち、いちばん内側のもの
  const category = findPath(nodes, (node) => node.type === "page" && node.url === url)
    ?.filter((node) => node.type === "folder")
    .at(-1);
  return (
    <DocsPage
      toc={toc}
      breadcrumb={{ enabled: false }}
      tableOfContent={{ component: <DocsToc headings={headings} reading={reading} /> }}
      tableOfContentPopover={{
        enabled: true,
        component: <DocsBar nodes={nodes} url={url} headings={headings} reading={reading} />,
      }}
    >
      <div data-docs-title className="relative">
        {/* カテゴリの名前は題名の上の余白に置き、あってもなくても題名の位置を変えない */}
        {category && (
          <p className="absolute bottom-full mb-1 text-sm leading-5 text-neutral-text-low">
            {category.name}
          </p>
        )}
        <DocsTitle>{page.title}</DocsTitle>
      </div>
      <DocsDescription>{page.description}</DocsDescription>
      <DocsBody>
        <MDX components={mdxComponents} />
      </DocsBody>
    </DocsPage>
  );
}
