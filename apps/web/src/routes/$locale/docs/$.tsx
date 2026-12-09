import { createFileRoute } from "@tanstack/react-router";

import { DocsView } from "@/docs/DocsView";
import { getDocsPage } from "@/docs/getDocsPage";
import { toSlugs } from "@/docs/path";
import { NotFound } from "@/layout/NotFound";
import { pageTitle, seo } from "@/seo";

/**
 * 本文を読み込む。読み込んでおくと、描画の途中で待たない。コレクションは、ドキュメント以外のページに
 * 読み込ませないよう、ここで import する
 */
async function preloadBody(path: string) {
  const { getDocEntry } = await import("@/docs/collection");
  await getDocEntry(path)?.preload();
}

export const Route = createFileRoute("/$locale/docs/$")({
  loader: async ({ params, context }) => {
    const data = await getDocsPage({
      data: { locale: context.locale, slugs: toSlugs(params._splat) },
    });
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
