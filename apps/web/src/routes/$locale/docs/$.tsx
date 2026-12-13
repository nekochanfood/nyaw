import { createFileRoute } from "@tanstack/react-router";

import { DocsView } from "@/docs/DocsView";
import { getDocsPage } from "@/docs/getDocsPage";
import { knownPage, rememberPages } from "@/docs/pageIndex";
import { toSlugs } from "@/docs/path";
import { NotFound } from "@/layout/NotFound";
import { pageTitle, seo } from "@/seo";

/**
 * 本文を読み込む。読み込んでおくと、描画の途中で待たない。コレクションは、ドキュメント以外のページに
 * 読み込ませないよう、ここで import する
 */
async function preloadBody(path: string) {
  const { getDocEntry } = await import("@/docs/collection");
  const entry = getDocEntry(path);
  await entry?.preload();
  return entry;
}

export const Route = createFileRoute("/$locale/docs/$")({
  loader: async ({ params, context }) => {
    const { locale } = context;
    const slugs = toSlugs(params._splat);
    // ブラウザで、前に受け取ったページの一覧に載っているページなら、サーバーに問い合わせず、本文だけを読み込む。
    // 問い合わせと本文の読み込みが順に並ぶと、ページを移るたびに往復が 2 回かかる
    const known = knownPage(locale, slugs);
    if (known) {
      const entry = await preloadBody(known.path);
      if (entry) return { ...known, title: entry.title, description: entry.description };
    }
    // 本文のコレクションは、問い合わせと並べて読み込む
    const [data] = await Promise.all([
      getDocsPage({ data: { locale, slugs } }),
      import("@/docs/collection"),
    ]);
    rememberPages(locale, data);
    await preloadBody(data.path);
    return data;
  },
  head: async ({ match, loaderData }) => {
    // 存在しないページ（404）にはデータがない
    if (!loaderData) return {};
    // 最初の表示（ハイドレーション）では、ブラウザで loader が実行されない。描画の前に実行される head でも
    // 読み込む。待たないと、サーバーが描画した本文がいったん消える
    await preloadBody(loaderData.path);
    const { locale, origin } = match.context;
    // ハイドレーションでは loader が実行されないので、ここで目次とページの一覧を覚える
    rememberPages(locale, loaderData);
    return seo({
      origin,
      locale,
      path: ["/docs", ...loaderData.slugs].join("/"),
      title: pageTitle(loaderData.title),
      description: loaderData.description,
    });
  },
  component: Docs,
  // loader が投げる 404 をここで受ける。親の $locale に任せると、そのレイアウトごと 404 の表示に置き換わる
  notFoundComponent: NotFound,
});

function Docs() {
  return <DocsView data={Route.useLoaderData()} />;
}
