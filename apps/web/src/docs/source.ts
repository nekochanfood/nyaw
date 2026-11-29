import { defineI18n } from "fumadocs-core/i18n";
import { loader } from "fumadocs-core/source";

import { docs } from "@/docs/collection";
import { docIcon } from "@/docs/icons";
import { defaultLocale, locales } from "@/i18n/config";

/**
 * ドキュメントのページと目次。URL は `/<言語>/docs/…`。言語ごとのファイルはディレクトリで分ける。
 * 訳のないページは英語で代用せず、存在しないページとする（訳が揃っていることはテストが確かめる）
 */
export const source = loader({
  baseUrl: "/docs",
  source: docs.toFumadocsSource(),
  icon: docIcon,
  i18n: defineI18n({
    languages: [...locales],
    defaultLanguage: defaultLocale,
    parser: "dir",
    fallbackLanguage: null,
  }),
});

/** 言語を除いたドキュメントのパス（`/docs`、`/docs/installation`）。sitemap.xml に載せる */
export const docsPagePaths = () =>
  source.getPages(defaultLocale).map((page) => page.url.slice(`/${defaultLocale}`.length));
