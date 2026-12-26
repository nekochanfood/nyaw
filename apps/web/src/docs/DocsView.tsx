import type { Node } from "fumadocs-core/page-tree";
import { deserializePageTree } from "fumadocs-core/source/client";
import { DocsLayout } from "fumadocs-ui/layouts/docs";
import { DocsBody, DocsPage, DocsTitle } from "fumadocs-ui/layouts/docs/page";
import { RootProvider } from "fumadocs-ui/provider/tanstack";
import { use, useMemo } from "react";

import { getDocEntry } from "@/docs/collection";
import { DocsSidebar } from "@/docs/DocsNav";
import { DocsOutline } from "@/docs/DocsOutline";
import { DocsToc } from "@/docs/DocsToc";
import { type DocEnv, type EnvAxis } from "@/docs/docEnv";
import { EnvBar, EnvTarget } from "@/docs/EnvSwitch";
import type { getDocsPage } from "@/docs/getDocsPage";
import { mdxComponents } from "@/docs/mdx";
import { PageIcons, pageIcons, QABadge } from "@/docs/QA";
import { PageSheet } from "@/docs/PageSheet";
import { outlineHeadings } from "@/docs/outline";
import { docsTranslations } from "@/docs/translations";
import { useReadingPosition } from "@/docs/useReadingPosition";
import { useLocale } from "@/i18n/index";
import { useProvideCorner } from "@/layout/corners";

/**
 * ドキュメントのページ。左に目次、中央に本文、右にページ内の見出しを並べる。fumadocs-ui からは本文の
 * 配置と部品を使い、目次、見出しの一覧、狭い画面の角のボタン（layout/corners）はサイトの部品にする。ヘッダー、言語の
 * 切り替えはサイトのものを使うので、fumadocs-ui の帯と目次は出さず、検索とテーマの機能は止める。
 * サイトの枠に合わせる指定は styles.css の「ドキュメント」の節にある
 */
export function DocsView({ data }: { data: Awaited<ReturnType<typeof getDocsPage>> }) {
  const locale = useLocale();
  const { path, slugs } = data;
  // 目次は、同じ言語の中で移る間は同じオブジェクトが届く（pageIndex.ts）。再生成せず、目次の状態を保持する
  const pageTree = useMemo(() => deserializePageTree(data.pageTree), [data.pageTree]);
  const url = ["", locale, "docs", ...slugs].join("/");
  useProvideCorner("pages", <PageSheet nodes={pageTree.children} url={url} />);
  return (
    <RootProvider
      search={{ enabled: false }}
      theme={{ enabled: false }}
      i18n={{ locale, translations: docsTranslations(locale) }}
    >
      <DocsLayout tree={pageTree} nav={{ enabled: false }} sidebar={{ enabled: false }}>
        <DocsSidebar nodes={pageTree.children} url={url} />
        {/* ページを移ったら再生成する。前のページの見出しの状態を残さない */}
        <Article key={path} path={path} nodes={pageTree.children} question={isQuestion(slugs)} />
      </DocsLayout>
    </RootProvider>
  );
}

/** Q&A（support/<カテゴリー>/<質問>）の1問のページか。題名に質問のバッジを付ける */
const isQuestion = (slugs: string[]) => slugs.length === 3 && slugs[0] === "support";

function Article({ path, nodes, question }: { path: string; nodes: Node[]; question: boolean }) {
  const page = getDocEntry(path);
  // path はサーバーが同じコレクションから返すので、見つからないのはデプロイ中のバージョンが入れ替わった場合に限る
  if (!page) throw new Error(`missing docs page: ${path}`);
  const { toc } = use(page.load());
  const MDX = page.body;
  const headings = outlineHeadings(toc);
  const reading = useReadingPosition(headings.map((heading) => heading.id));
  useProvideCorner(
    "outline",
    headings.length > 0 ? <DocsOutline headings={headings} reading={reading} /> : null,
  );
  const target = "target" in page && page.target ? (page.target as Partial<DocEnv>) : undefined;
  const env = "env" in page && Array.isArray(page.env) ? (page.env as readonly EnvAxis[]) : [];
  return (
    <DocsPage
      toc={toc}
      breadcrumb={{ enabled: false }}
      tableOfContent={{ component: <DocsToc headings={headings} reading={reading} /> }}
      tableOfContentPopover={{ enabled: false }}
    >
      <div data-docs-title className="flex flex-col gap-3">
        <DocsTitle>
          {question && <QABadge kind="Q" />}
          {page.title}
        </DocsTitle>
        {target && <EnvTarget target={target} />}
        {env.length > 0 && <EnvBar axes={env} />}
      </div>
      <DocsBody>
        <PageIcons value={pageIcons(nodes)}>
          <MDX components={mdxComponents} />
        </PageIcons>
      </DocsBody>
    </DocsPage>
  );
}
