import type { Node } from "fumadocs-core/page-tree";
import { describe, expect, it } from "vitest";

import { docsPagePaths, source } from "@/docs/source";
import { locales } from "@/i18n/config";

/** ルートの「はじめに」に続くページ。目次の順に並べる（カテゴリの中は URL に含めない） */
const PAGES = [
  "/installation",
  "/usage",
  "/features",
  "/features/dashboard",
  "/features/dashboard/menu",
  "/features/dashboard/launcher",
  "/features/dashboard/now-playing",
  "/features/dashboard/quick-settings",
  "/features/mirroring",
  "/features/mirroring/drag-out",
  "/features/panels",
  "/features/panels/navigation-bar",
  "/features/panels/grab-and-move",
  "/features/panels/docking",
  "/features/panels/hold-in-hand",
  "/features/panels/corner-resize",
  "/features/panels/level-of-detail",
  "/features/parts/tooltips",
  "/features/parts/quit-dialog",
  "/features/parts/link-dialog",
  "/features/parts/sounds",
  "/features/wrist",
  "/features/wrist/watch-faces",
  "/features/notifications",
  "/features/keyboard",
  "/features/keyboard/os-keyboard",
  "/features/pointer",
  "/features/controls",
  "/features/controls/controllers",
  "/features/controls/hand-tracking",
  "/features/controls/controller-guide",
  "/features/controls/emulator",
  "/features/setup-wizard",
  "/features/tutorial",
  "/features/settings",
  "/features/settings/general",
  "/features/settings/appearance",
  "/features/settings/input",
  "/features/settings/display",
  "/features/settings/pointer",
  "/features/settings/keyboard",
  "/features/settings/accessibility",
  "/features/settings/update",
  "/features/settings/gnome-extension",
  "/features/settings/about",
  "/updates",
  "/troubleshooting",
  "/faq",
  "/building",
  "/contributing",
  "/release-notes",
  "/brand-guidelines",
];

/** 目次の項目を、カテゴリの中も含めて上から並べる */
const flatten = (nodes: Node[]): Node[] =>
  nodes.flatMap((node) => (node.type === "folder" ? [node, ...flatten(node.children)] : [node]));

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
      const urls = flatten(source.getPageTree(locale).children).flatMap((node) =>
        node.type === "page" ? [node.url] : [],
      );
      expect(urls).toEqual(["", ...PAGES].map((path) => `/${locale}/docs${path}`));
    }
  });

  it("ページをカテゴリに分け、カテゴリは URL に含めない", () => {
    const categories = source
      .getPageTree("ja")
      .children.flatMap((node) =>
        node.type === "folder" ? [[node.name, !!node.defaultOpen, node.children.length]] : [],
      );
    expect(categories).toEqual([
      ["利用者向け", true, 6],
      ["開発者向け", false, 2],
    ]);
    expect(source.getPage(["building"], "ja")?.url).toBe("/ja/docs/building");
  });

  it("目次の項目にアイコンを付け、同じページはどの言語でも同じアイコンにする", () => {
    for (const page of source.getPages("en")) {
      expect(source.getPage(page.slugs, "ja")?.data.icon, page.url).toBe(page.data.icon);
    }
    for (const locale of locales) {
      for (const node of flatten(source.getPageTree(locale).children)) {
        expect(node.type !== "separator" && node.icon, JSON.stringify(node.name)).toBeTruthy();
      }
    }
  });

  it("本文と見出しの一覧を読み込める", async () => {
    const page = source.getPage(["installation"], "en");
    const { toc } = await page!.data.load();
    // ページはまだ空白なので、見出しの一覧も空である
    expect(toc).toEqual([]);
  });

  it("サイトマップには、言語を除いたパスを渡す", () => {
    expect(docsPagePaths().sort()).toEqual(["", ...PAGES].map((path) => `/docs${path}`).sort());
  });
});
