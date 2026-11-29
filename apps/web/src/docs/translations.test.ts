import { uiTranslations } from "fumadocs-ui/i18n";
import { describe, expect, it } from "vitest";

import { docsTranslations } from "@/docs/translations";
import { locales } from "@/i18n/config";

describe("docsTranslations", () => {
  it("fumadocs-ui が定めるキーに、訳を割り当てる", () => {
    // fumadocs-ui の更新でキーが変わると、部品の文言が英語に戻る
    const known: readonly string[] = uiTranslations().keys;
    for (const locale of locales) {
      for (const [key, text] of Object.entries(docsTranslations(locale))) {
        expect(known, key).toContain(key);
        // 訳がないと、translate はキーの名前を返す
        expect(text, `${locale}: ${key}`).not.toMatch(/^[a-z_]+$/);
      }
    }
  });

  it("日本語のページには日本語の訳を渡す", () => {
    expect(docsTranslations("ja")["On this page(table of contents)"]).toBe("このページの内容");
    expect(docsTranslations("en")["On this page(table of contents)"]).toBe("On this page");
  });
});
