import { expect, test } from "@playwright/test";

// Adobe Fonts のキットは、ビルド時に環境変数で渡したときだけ読み込む（src/fonts.ts）。渡していなければ確かめない
test.skip(!process.env.VITE_ADOBE_FONTS_KIT_ID, "VITE_ADOBE_FONTS_KIT_ID がない");

/** document.fonts に登録された、読み込み済みの書体の名前。check() は一致する書体がないときも true を返すので使わない */
const loadedFamilies = (page: import("@playwright/test").Page) =>
  page.evaluate(async () => {
    await document.fonts.ready;
    return [...document.fonts].filter((f) => f.status === "loaded").map((f) => f.family);
  });

for (const [path, family] of [
  ["/en", "helvetica-lt-pro"],
  ["/ja", "hiragino-kaku-gothic-pron"],
] as const) {
  test(`${path} で ${family} を読み込む`, async ({ page }) => {
    const kit = page.waitForResponse((r) => {
      try {
        return new URL(r.url()).hostname === "use.typekit.net";
      } catch {
        return false;
      }
    });
    await page.goto(path);
    // 200 以外は、キットの ID が違うか、キットが公開されていない
    expect((await kit).status()).toBe(200);
    await expect
      .poll(async () => (await loadedFamilies(page)).map((f) => f.replaceAll('"', "")))
      .toContain(family);
  });
}
