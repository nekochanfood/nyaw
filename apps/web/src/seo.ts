import { createServerFn } from "@tanstack/react-start";
import { getRequest } from "@tanstack/react-start/server";

import { type Locale, locales } from "@/i18n/config";

/** 公開しているオリジン。canonical や OGP 画像は絶対 URL で指定する */
export const getOrigin = createServerFn().handler(() => new URL(getRequest().url).origin);

/** ページのタイトル。「（ページ名） / nyaw」 */
export const pageTitle = (page: string) => `${page} / nyaw`;

/** ページの head。`path` は言語を除いたパス（`/`、`/download`） */
export function seo({
  origin,
  locale,
  path,
  title,
  description,
}: {
  origin: string;
  locale: Locale;
  path: string;
  title: string;
  description: string;
}) {
  const url = (l: Locale) => `${origin}/${l}${path === "/" ? "" : path}`;
  const imagePath =
    path === "/"
      ? "/index"
      : path === "/download" || path === "/donate"
        ? path
        : `/${locale}${path}`;
  const image = `${origin}/og${imagePath}.png`;
  return {
    meta: [
      { title },
      { name: "description", content: description },
      { property: "og:type", content: "website" },
      { property: "og:site_name", content: "nyaw" },
      { property: "og:title", content: title },
      { property: "og:description", content: description },
      { property: "og:url", content: url(locale) },
      { property: "og:locale", content: locale },
      { property: "og:image", content: image },
      { property: "og:image:width", content: "1200" },
      { property: "og:image:height", content: "630" },
      { property: "og:image:alt", content: title },
      { name: "twitter:card", content: "summary_large_image" },
      { name: "twitter:image", content: image },
      { name: "twitter:image:alt", content: title },
      { name: "twitter:title", content: title },
      { name: "twitter:description", content: description },
    ],
    links: [
      { rel: "canonical", href: url(locale) },
      ...locales.map((l) => ({ rel: "alternate", hrefLang: l, href: url(l) })),
      { rel: "alternate", hrefLang: "x-default", href: `${origin}${path}` },
    ],
  };
}
