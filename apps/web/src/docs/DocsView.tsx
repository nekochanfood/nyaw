import { useFumadocsLoader } from "fumadocs-core/source/client";
import { DocsLayout } from "fumadocs-ui/layouts/docs";
import { DocsBody, DocsDescription, DocsPage, DocsTitle } from "fumadocs-ui/layouts/docs/page";
import { RootProvider } from "fumadocs-ui/provider/tanstack";
import { use } from "react";

import { docs } from "@/docs/collection";
import { DocsToc } from "@/docs/DocsToc";
import type { getDocsPage } from "@/docs/getDocsPage";
import { mdxComponents } from "@/docs/mdx";
import { docsTranslations } from "@/docs/translations";
import { useLocale } from "@/i18n/index";

/**
 * ドキュメントのページ。左に目次、中央に本文、右にページ内の見出しを並べる。
 * ヘッダー、テーマ、言語の切り替えはサイトのものを使うので、fumadocs-ui の同じ機能は止める。
 * サイトの枠に合わせる指定は styles.css の「ドキュメント」の節にある
 */
export function DocsView({ data }: { data: Awaited<ReturnType<typeof getDocsPage>> }) {
  const locale = useLocale();
  const { path, pageTree } = useFumadocsLoader(data);
  return (
    <RootProvider
      search={{ enabled: false }}
      theme={{ enabled: false }}
      i18n={{ locale, translations: docsTranslations(locale) }}
    >
      <DocsLayout
        tree={pageTree}
        // 左の目次と狭い画面の帯に、題名のリンクを置かない。ドキュメントの先頭へは、目次の項目から移る
        slots={{ navTitle: NoTitle }}
        themeSwitch={{ enabled: false }}
        searchToggle={{ enabled: false }}
        i18n={false}
        sidebar={{ collapsible: false }}
      >
        {/* ページを移ったら作り直す。前のページの目次の状態を残さない */}
        <Article key={path} path={path} />
      </DocsLayout>
    </RootProvider>
  );
}

const NoTitle = () => null;

function Article({ path }: { path: string }) {
  const page = docs.getPage(path);
  // path はサーバーが同じコレクションから返すので、見つからないのは配信中の版が入れ替わった場合に限る
  if (!page) throw new Error(`missing docs page: ${path}`);
  const { toc } = use(page.load());
  const MDX = page.body;
  return (
    <DocsPage toc={toc} tableOfContent={{ component: <DocsToc items={toc} /> }}>
      <DocsTitle>{page.title}</DocsTitle>
      <DocsDescription>{page.description}</DocsDescription>
      <DocsBody>
        <MDX components={mdxComponents} />
      </DocsBody>
    </DocsPage>
  );
}
