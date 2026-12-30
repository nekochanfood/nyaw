import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import { defaultLocale, locales } from "@/i18n/config";

const css = readFileSync(new URL("../typography.css", import.meta.url), "utf8");

/** 言語ブロックの本文（CSS 宣言の並び） */
const block = (locale: string) =>
  css.match(new RegExp(`\\[lang\\|="${locale}"\\] \\{([^}]*)\\}`))?.[1] ?? "";

/** 言語ブロック内で指定している CSS プロパティー名の一覧 */
const declared = (locale: string) =>
  [
    ...block(locale)
      .replace(/\/\*[\s\S]*?\*\//g, "")
      .matchAll(/([\w-]+)\s*:/g),
  ]
    .map((m) => m[1])
    .sort();

/** 言語ブロック内の `--font-sans` の値 */
const fontSans = (locale: string) =>
  block(locale)
    .match(/--font-sans\s*:\s*([^;]+);/)?.[1]
    ?.trim() ?? "";

describe("言語ごとの文字組み", () => {
  it("すべての言語に本文の書体の指定がある", () => {
    for (const locale of locales) expect(declared(locale), locale).toContain("--font-sans");
  });

  it("すべての言語で欧文に Helvetica LT Pro を優先する", () => {
    for (const locale of locales) expect(fontSans(locale), locale).toMatch(/^"helvetica-lt-pro",/);
  });

  it("すべての言語が同じ種類の指定を持つ", () => {
    for (const locale of locales) expect(declared(locale), locale).toEqual(declared(defaultLocale));
  });
});
