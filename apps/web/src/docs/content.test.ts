import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

import { source } from "@/docs/source";
import { type Locale, locales } from "@/i18n/config";
import { SPACED_NUMBER, TOUCHING_LATIN } from "@/i18n/textRules";

const root = fileURLToPath(new URL("../../../../docs/", import.meta.url));
const files = (locale: Locale) =>
  readdirSync(root + locale, { recursive: true, encoding: "utf8" })
    .map((file) => file.replaceAll("\\", "/"))
    .filter((file) => /\.(mdx|json)$/.test(file))
    .sort();
const pages = (locale: Locale) =>
  files(locale)
    .filter((file) => file.endsWith(".mdx"))
    .map((file) => ({
      file: `${locale}/${file}`,
      text: readFileSync(`${root}${locale}/${file}`, "utf8"),
    }));

/** 本文として表示される文章の行。コード、リンクの URL、タグと frontmatter の名前は除く */
function prose(mdx: string) {
  return (
    mdx
      .replace(/^```[\s\S]*?^```/gm, "")
      // コードは英字の1語とみなし、前後の半角スペースの規則を適用する
      .replace(/`[^`\n]*`/g, "x")
      .replace(/\]\([^)]*\)/g, "]")
      // タグは、表示される title の値だけを残す
      .replace(/<[A-Za-z/][^>]*?(?:title="([^"]*)")?[^>]*>/g, "$1")
      .replace(/^icon: .*$/gm, "")
      .replace(/^(title|description): /gm, "")
      .split("\n")
      .map((line) => line.trim())
      .filter(Boolean)
  );
}

describe("ドキュメントの本文", () => {
  it("絵のバッジは、同じ番号の見出し（[#anchor+番号]）と本文のバッジ（Mark）に対応する", () => {
    for (const locale of locales)
      for (const { file, text } of pages(locale))
        for (const [shot] of text.matchAll(/<Shot\b[\s\S]*?\/>/g)) {
          const anchor = /anchor="([^"]+)"/.exec(shot)?.[1];
          if (!anchor) continue;
          const numbers = [...shot.matchAll(/\[(\d+), "/g)].map((match) => match[1]);
          expect(numbers.length, file).toBeGreaterThan(0);
          for (const n of numbers) {
            const heading = new RegExp(
              `^#{1,6}\\s+.*<Mark n=\\{${n}\\} />.*\\[#${anchor}${n}\\]`,
              "m",
            );
            expect(text, `${file} #${anchor}${n}`).toMatch(heading);
          }
        }
  });

  it("すべての言語に同じファイルがある", () => {
    for (const locale of locales) expect(files(locale), locale).toEqual(files("en"));
  });

  it("どのディレクトリの meta.json も、中のページとカテゴリをすべて並べる", () => {
    for (const locale of locales) {
      const all = files(locale);
      // ページのあるディレクトリー（先頭は空文字列）
      const directories = new Set(all.map((file) => file.slice(0, file.lastIndexOf("/") + 1)));
      for (const directory of directories) {
        const meta = `${directory}meta.json`;
        const { pages: listed } = JSON.parse(readFileSync(`${root}${locale}/${meta}`, "utf8"));
        const children = new Set(
          all
            .filter((file) => file.startsWith(directory) && file !== meta)
            .map((file) =>
              file
                .slice(directory.length)
                .split("/")[0]!
                .replace(/\.mdx$/, ""),
            ),
        );
        expect([...listed].sort(), `${locale}/${meta}`).toEqual([...children].sort());
      }
    }
  });

  it("サイト内のリンクは、同じ言語の存在するページを指す", () => {
    for (const locale of locales) {
      for (const { file, text } of pages(locale)) {
        const links = [...text.matchAll(/(?:href="|\]\()(\/[^")#]*)/g)].map((m) => m[1] ?? "");
        for (const link of links) {
          const [, first, section, ...slugs] = link.split("/");
          expect([first, section], `${file}: ${link}`).toEqual([locale, "docs"]);
          expect(source.getPage(slugs, locale), `${file}: ${link}`).toBeDefined();
        }
      }
    }
  });

  it("日本語の和欧文の間には半角スペースを入れ、数字の前後には入れない", () => {
    for (const { file, text } of pages("ja")) {
      for (const line of prose(text)) {
        expect(line, file).not.toMatch(TOUCHING_LATIN);
        expect(line, file).not.toMatch(SPACED_NUMBER);
      }
    }
  });

  it("日本語・中国語の文の途中で改行しない", () => {
    // 改行は表示では半角スペースになるので、日本語・中国語の文字どうしの間に空きができる
    const cjk = String.raw`[\u3000-\u30ff\u3400-\u9fff\uff00-\uffef]`;
    for (const locale of ["ja", "zh-Hans", "zh-Hant"])
      for (const { file, text } of pages(locale)) {
        expect(text, file).not.toMatch(new RegExp(`${cjk}\n[ \t]*${cjk}`));
      }
  });

  it("中国語の文書では漢字と半角英数字の間に半角スペースを入れる", () => {
    const han = String.raw`[\u3400-\u9fff]`;
    const touching = new RegExp(`(${han}[A-Za-z0-9]|[A-Za-z0-9]${han})`);
    for (const locale of ["zh-Hans", "zh-Hant"]) {
      for (const { file, text } of pages(locale)) {
        for (const line of prose(text).map((l) => l.replace(/\{[^}]+\}/g, "n"))) {
          expect(touching.test(line), `${file}: ${line}`).toBe(false);
        }
      }
    }
  });

  it("環境切り替え（<Env>）で使う軸と frontmatter の env 宣言が一致する", () => {
    for (const locale of locales) {
      for (const { file, text } of pages(locale)) {
        const declared =
          /^env:\s*\[([^\]]*)\]/m
            .exec(text)?.[1]
            ?.split(",")
            .map((item) => item.trim())
            .filter(Boolean)
            .sort() ?? [];
        const used = new Set<string>();
        for (const [tag] of text.matchAll(/<Env\b[^>]*>/g)) {
          for (const axis of ["os", "wm", "runtime", "device"]) {
            if (new RegExp(`\\b${axis}=`).test(tag)) used.add(axis);
          }
        }
        expect(declared, file).toEqual([...used].sort());
      }
    }
  });
});
