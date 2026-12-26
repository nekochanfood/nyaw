import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { getDocEntry } from "@/docs/collection";
import { forgetPages, knownPage, pageUrl, rememberPages } from "@/docs/pageIndex";
import { docsPageFiles, source } from "@/docs/source";
import { locales } from "@/i18n/config";

const localePages = async (locale: string) => ({
  pageTree: await source.serializePageTree(source.getPageTree(locale)),
  files: docsPageFiles(locale),
});

describe("docsPageFiles", () => {
  it("言語のすべてのページの本文のファイルを、URL で引ける", () => {
    for (const locale of locales) {
      const files = docsPageFiles(locale);
      const pages = source.getPages(locale);
      expect(pages.length, locale).toBeGreaterThan(0);
      expect(Object.keys(files)).toHaveLength(pages.length);
      for (const page of pages) expect(files[page.url], page.url).toBe(page.path);
    }
  });

  it("引いたファイルの題名と説明は、サーバーが返すものと同じ", () => {
    // サーバーに問い合わせないときは、題名と説明をブラウザーのコレクションから取得する
    for (const locale of locales) {
      for (const page of source.getPages(locale)) {
        const entry = getDocEntry(docsPageFiles(locale)[page.url]);
        expect(entry?.title, page.url).toBe(page.data.title);
        expect(entry?.description, page.url).toBe(page.data.description);
      }
    }
  });
});

describe("pageUrl", () => {
  it("source の URL と同じ形にする", () => {
    for (const locale of locales) {
      for (const page of source.getPages(locale)) {
        expect(pageUrl(locale, page.slugs)).toBe(page.url);
      }
    }
  });
});

describe("knownPage", () => {
  beforeEach(() => {
    vi.stubGlobal("window", {});
  });
  afterEach(() => {
    forgetPages();
    vi.unstubAllGlobals();
  });

  it("覚えた一覧のページは、本文のファイルと、覚えた目次そのものを返す", async () => {
    const pages = await localePages("ja");
    rememberPages("ja", pages);
    const known = knownPage("ja", ["features", "wrist"]);
    expect(known?.path).toBe(source.getPage(["features", "wrist"], "ja")?.path);
    expect(known?.slugs).toEqual(["features", "wrist"]);
    expect(known?.pageTree).toBe(pages.pageTree);
    expect(knownPage("ja", [])?.path).toBe(source.getPage([], "ja")?.path);
  });

  it("一覧を覚えていない言語と、一覧にないページは返さない", async () => {
    rememberPages("ja", await localePages("ja"));
    expect(knownPage("en", ["features", "wrist"])).toBeUndefined();
    expect(knownPage("ja", ["no-such-page"])).toBeUndefined();
    expect(knownPage("ja", ["constructor"])).toBeUndefined();
  });

  it("サーバーでは覚えない", async () => {
    vi.unstubAllGlobals();
    rememberPages("ja", await localePages("ja"));
    vi.stubGlobal("window", {});
    expect(knownPage("ja", [])).toBeUndefined();
  });
});
