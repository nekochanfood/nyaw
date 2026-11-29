import { describe, expect, it } from "vitest";

import { negotiateLocale, switchLocale } from "@/i18n/config";
import { messages, translate } from "@/i18n/index";
import { AMERICAN_SPELLING, SPACED_NUMBER, TOUCHING_LATIN } from "@/i18n/textRules";

const entries = (locale: "en" | "ja"): [string, string][] =>
  Object.entries(messages[locale]).flatMap(([ns, keys]) =>
    Object.entries(keys as Record<string, string>).map(
      ([key, text]) => [`${ns}.${key}`, text] as [string, string],
    ),
  );
const placeholders = (text: string) => [...text.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();

describe("翻訳リソース", () => {
  it("英語と日本語でキーと変数が一致する", () => {
    const ja = new Map(entries("ja"));
    for (const [key, text] of entries("en")) {
      expect(ja.has(key), key).toBe(true);
      expect(placeholders(ja.get(key) ?? ""), key).toEqual(placeholders(text));
    }
    expect(ja.size).toBe(entries("en").length);
  });

  it("英語はイギリス英語の綴りで書く", () => {
    for (const [key, text] of entries("en")) expect(text, key).not.toMatch(AMERICAN_SPELLING);
  });

  it("日本語の和欧文の間には半角スペースを入れ、数字の前後には入れない", () => {
    for (const [key, text] of entries("ja")) {
      expect(text, key).not.toMatch(TOUCHING_LATIN);
      expect(text, key).not.toMatch(SPACED_NUMBER);
    }
  });
});

describe("translate", () => {
  it("言語ごとの訳を引く", () => {
    expect(translate("en", "nav", "download")).toBe("Download");
    expect(translate("ja", "nav", "download")).toBe("ダウンロード");
  });
});

describe("negotiateLocale", () => {
  it("cookie を Accept-Language より優先する", () => {
    expect(negotiateLocale("a=1; locale=ja", "en-GB,en;q=0.9")).toBe("ja");
  });

  it("対応していない cookie は無視して Accept-Language を見る", () => {
    expect(negotiateLocale("locale=fr", "fr-FR,ja;q=0.8")).toBe("ja");
  });

  it("どちらもなければ英語", () => {
    expect(negotiateLocale(null, null)).toBe("en");
    expect(negotiateLocale("", "de")).toBe("en");
  });
});

describe("switchLocale", () => {
  it("先頭の言語だけを替える", () => {
    expect(switchLocale("/ja/download", "en")).toBe("/en/download");
    expect(switchLocale("/en", "ja")).toBe("/ja");
    expect(switchLocale("/ja/", "en")).toBe("/en");
  });

  it("言語のないパスには前に付ける", () => {
    expect(switchLocale("/", "ja")).toBe("/ja");
    expect(switchLocale("/download", "en")).toBe("/en/download");
  });
});
