import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import { defaultLocale, locales } from "@/i18n/config";

const css = readFileSync(new URL("../typography.css", import.meta.url), "utf8");

/** 言語のブロックで指定しているプロパティの名前 */
const declared = (locale: string) => {
  const body = css.match(new RegExp(`\\[lang\\|="${locale}"\\] \\{([^}]*)\\}`))?.[1] ?? "";
  return [...body.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/([\w-]+)\s*:/g)]
    .map((m) => m[1])
    .sort();
};

describe("言語ごとの文字組み", () => {
  it("すべての言語に本文の書体の指定がある", () => {
    for (const locale of locales) expect(declared(locale), locale).toContain("--font-sans");
  });

  it("すべての言語が同じ種類の指定を持つ", () => {
    for (const locale of locales) expect(declared(locale), locale).toEqual(declared(defaultLocale));
  });
});
