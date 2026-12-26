import { notFound } from "@tanstack/react-router";
import { createServerFn } from "@tanstack/react-start";

import { parseDocsRequest } from "@/docs/request";
import { docsPageFiles, fixtureSource, source } from "@/docs/source";

/**
 * 表示するページと、その言語の目次とページの一覧。本文は含めない（ブラウザーが docs/collection から読み込む）。
 * 目次はサーバーで組み立てて、ブラウザーに loader を持ち込まない
 */
export const getDocsPage = createServerFn()
  .validator(parseDocsRequest)
  .handler(async ({ data: { locale, slugs } }) => {
    const page = source.getPage(slugs, locale) ?? fixtureSource?.getPage(slugs, locale);
    if (!page) throw notFound();
    return {
      path: page.path,
      slugs: page.slugs,
      title: page.data.title,
      description: page.data.description,
      pageTree: await source.serializePageTree(source.getPageTree(locale)),
      // ブラウザーは、同じ言語の次からのページをこれで引き、サーバーに問い合わせない
      files: docsPageFiles(locale),
    };
  });
