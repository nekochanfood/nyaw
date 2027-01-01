import { describe, expect, it } from "vitest";

import { locales } from "@/i18n/config";
import { pageTitle, seo } from "@/seo";

const origin = "https://preview.example:8443";
const title = pageTitle("ダウンロード");
const description = "nyaw をダウンロードする";

describe("seo", () => {
  it.each([
    ["/", "index"],
    ["/about", "ja/about"],
    ["/download", "download"],
    ["/donate", "donate"],
    ["/docs", "ja/docs"],
    ["/docs/plugins/api", "ja/docs/plugins/api"],
  ])("%s の共有画像に絶対 URL を使う", (path, file) => {
    const { meta } = seo({ origin, locale: "ja", path, title, description });
    const content = `${origin}/og/${file}.png`;
    expect(meta).toContainEqual({ property: "og:image", content });
    expect(meta).toContainEqual({ name: "twitter:image", content });
    expect(meta).toContainEqual({ name: "twitter:card", content: "summary_large_image" });
  });

  it.each([
    { locale: "ja", path: "/", canonicalPath: "/ja", localizedSuffix: "" },
    {
      locale: "en",
      path: "/docs/updates",
      canonicalPath: "/en/docs/updates",
      localizedSuffix: "/docs/updates",
    },
  ])("$path の canonical と言語別リンクを出す（$locale）", (page) => {
    const { links, meta } = seo({
      origin,
      locale: page.locale,
      path: page.path,
      title,
      description,
    });
    const canonical = origin + page.canonicalPath;
    expect(links.filter((link) => link.rel === "canonical")).toEqual([
      { rel: "canonical", href: canonical },
    ]);
    expect(links.filter((link) => link.rel === "alternate")).toHaveLength(locales.length + 1);
    for (const hrefLang of locales) {
      expect(links).toContainEqual({
        rel: "alternate",
        hrefLang,
        href: `${origin}/${hrefLang}${page.localizedSuffix}`,
      });
    }
    expect(links).toContainEqual({
      rel: "alternate",
      hrefLang: "x-default",
      href: origin + page.path,
    });
    expect(meta).toContainEqual({ property: "og:url", content: canonical });
    expect(meta).toContainEqual({ property: "og:locale", content: page.locale });
  });

  it("ページのタイトルと説明を検索結果と共有用のメタデータに渡す", () => {
    const { meta } = seo({ origin, locale: "ja", path: "/download", title, description });
    expect(title).toBe("ダウンロード / nyaw");
    expect(meta).toEqual(
      expect.arrayContaining([
        { title },
        { name: "description", content: description },
        { property: "og:title", content: title },
        { property: "og:description", content: description },
        { name: "twitter:title", content: title },
        { name: "twitter:description", content: description },
      ]),
    );
  });
});
