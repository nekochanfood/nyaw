import { defineI18n } from "fumadocs-core/i18n";
import { loader } from "fumadocs-core/source";

import { docs, e2eDocs } from "@/docs/collection";
import { docIcon } from "@/docs/icons";
import { defaultLocale, locales } from "@/i18n/config";

/**
 * ドキュメントのページと目次。URL は `/<言語>/docs/…`。言語ごとのファイルはディレクトリで分ける。
 * 訳のないページは英語で代用せず、存在しないページとする（訳が揃っていることはテストが確かめる）
 */
const config = {
  baseUrl: "/docs",
  icon: docIcon,
  i18n: defineI18n({
    languages: [...locales],
    defaultLanguage: defaultLocale,
    parser: "dir",
    fallbackLanguage: null,
  }),
};
export const source = loader({ ...config, source: docs.toFumadocsSource() });
export const fixtureSource = e2eDocs && loader({ ...config, source: e2eDocs.toFumadocsSource() });

/** 言語を除いたドキュメントのパス（`/docs`、`/docs/installation`）。sitemap.xml に載せる */
export const docsPagePaths = () =>
  source.getPages(defaultLocale).map((page) => page.url.slice(`/${defaultLocale}`.length));
