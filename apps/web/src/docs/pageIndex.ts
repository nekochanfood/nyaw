import type { SerializedPageTree } from "fumadocs-core/source/client";

/** サーバー（getDocsPage）から受け取る、言語の目次とページの一覧（URL から本文のファイルへの対応） */
type LocalePages = { pageTree: SerializedPageTree; files: Record<string, string> };

/** ページの URL（`/<言語>/docs/…`） */
export const pageUrl = (locale: string, slugs: string[]) =>
  ["", locale, "docs", ...slugs].join("/");

/** 言語ごとの、受け取った目次とページの一覧。ブラウザーでのみ使用する（サーバーではリクエストをまたいで保持しない） */
const known = new Map<string, LocalePages>();

/** 受け取った目次とページの一覧をキャッシュする。同じ言語の次のページは、これで本文ファイルを引き、サーバーに問い合わせない */
export function rememberPages(locale: string, pages: LocalePages) {
  if (typeof window === "undefined" || known.get(locale)?.pageTree === pages.pageTree) return;
  known.set(locale, { pageTree: pages.pageTree, files: pages.files });
}

/**
 * キャッシュ済みの一覧に載っているページなら、その本文ファイルと、目次およびページ一覧を返す。目次はキャッシュ済みのものと同一
 * オブジェクトを返すため、ページを遷移しても目次を再生成しない。載っていないページ（存在しないページを含む）は undefined
 */
export function knownPage(locale: string, slugs: string[]) {
  const pages = known.get(locale);
  const url = pageUrl(locale, slugs);
  if (!pages || !Object.hasOwn(pages.files, url)) return undefined;
  return { path: pages.files[url], slugs, ...pages };
}

/** テスト用に、キャッシュ済みの目次とページ一覧をクリアする */
export const forgetPages = () => known.clear();
