import { describe, expect, it } from "vitest";

import { docsPagePaths, source } from "@/docs/source";
import { locales } from "@/i18n/config";

describe("ドキュメントの source", () => {
  it("URL は言語、docs、ページの順になる", () => {
    expect(source.getPage([], "en")?.url).toBe("/en/docs");
    expect(source.getPage(["installation"], "ja")?.url).toBe("/ja/docs/installation");
  });

  it("言語ごとの本文を返す", () => {
    expect(source.getPage(["installation"], "en")?.data.title).toBe("Installation");
    expect(source.getPage(["installation"], "ja")?.data.title).toBe("インストール");
  });

  it("存在しないページは返さない", () => {
    expect(source.getPage(["missing"], "en")).toBeUndefined();
    expect(source.getPage(["en", "installation"], "en")).toBeUndefined();
  });

  it("目次は meta.json の順に並び、同じ言語のページを指す", () => {
    for (const locale of locales) {
      const urls = source
        .getPageTree(locale)
        .children.flatMap((node) => (node.type === "page" ? [node.url] : []));
      expect(urls).toEqual(
        ["", "/installation", "/updates", "/building"].map((path) => `/${locale}/docs${path}`),
      );
    }
  });

  it("目次の項目にアイコンを付け、同じページはどの言語でも同じアイコンにする", () => {
    for (const page of source.getPages("en")) {
      expect(source.getPage(page.slugs, "ja")?.data.icon, page.url).toBe(page.data.icon);
    }
    for (const locale of locales) {
      for (const node of source.getPageTree(locale).children) {
        expect(node.type === "page" && node.icon, JSON.stringify(node.name)).toBeTruthy();
      }
    }
  });

  it("本文と見出しの一覧を読み込める", async () => {
    const page = source.getPage(["installation"], "en");
    const { toc } = await page!.data.load();
    expect(toc.map((item) => item.url)).toContain("#linux");
  });

  it("サイトマップには、言語を除いたパスを渡す", () => {
    expect(docsPagePaths().sort()).toEqual([
      "/docs",
      "/docs/building",
      "/docs/installation",
      "/docs/updates",
    ]);
  });
});
