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
    // ブラウザーで過去に受け取ったページ一覧に含まれるページなら、サーバーに問い合わせず本文だけを読み込む。
    // 問い合わせと本文の読み込みが直列になると、ページ遷移のたびに2回の往復が発生する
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
    // 初回表示（ハイドレーション）ではブラウザー側で loader が実行されない。描画前に実行される head でも
    // 読み込む。待たないと、サーバーが描画した本文が一瞬消える
    await preloadBody(loaderData.path);
    const { locale, origin } = match.context;
    // ハイドレーションでは loader が実行されないため、ここで目次とページ一覧をキャッシュする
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
  // loader が投げる404をここで捕捉する。親の `$locale` に任せると、レイアウトごと404表示に置き換わる
  notFoundComponent: NotFound,
});

function Docs() {
  return <DocsView data={Route.useLoaderData()} />;
}
