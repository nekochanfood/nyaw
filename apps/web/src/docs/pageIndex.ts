import type { SerializedPageTree } from "fumadocs-core/source/client";

/** サーバー（getDocsPage）から受け取る、言語の目次とページの一覧（URL から本文のファイルへの対応） */
type LocalePages = { pageTree: SerializedPageTree; files: Record<string, string> };

/** ページの URL（`/<言語>/docs/…`） */
export const pageUrl = (locale: string, slugs: string[]) =>
  ["", locale, "docs", ...slugs].join("/");

/** 言語ごとの、受け取った目次とページの一覧。ブラウザでだけ使う（サーバーでは、リクエストをまたいで持たない） */
const known = new Map<string, LocalePages>();

/** 受け取った目次とページの一覧を覚える。同じ言語の次のページは、これで本文のファイルを引き、サーバーに問い合わせない */
export function rememberPages(locale: string, pages: LocalePages) {
  if (typeof window === "undefined" || known.get(locale)?.pageTree === pages.pageTree) return;
  known.set(locale, { pageTree: pages.pageTree, files: pages.files });
}

/**
 * 覚えた一覧に載っているページなら、その本文のファイルと、目次とページの一覧を返す。目次は覚えたものと同じ
 * オブジェクトを返すので、ページを移っても目次を作り直さない。載っていないページ（存在しないページを含む）は undefined
 */
export function knownPage(locale: string, slugs: string[]) {
  const pages = known.get(locale);
  const url = pageUrl(locale, slugs);
  if (!pages || !Object.hasOwn(pages.files, url)) return undefined;
  return { path: pages.files[url], slugs, ...pages };
}

/** テスト用に、覚えた目次とページの一覧を捨てる */
export const forgetPages = () => known.clear();
