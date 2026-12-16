import { expect, test } from "@playwright/test";

// Adobe Fonts のキットは、ビルド時に環境変数で渡したときだけ読み込む（src/fonts.ts）。渡していなければ確かめない
const kitId = process.env.VITE_ADOBE_FONTS_KIT_ID;
test.skip(!kitId, "VITE_ADOBE_FONTS_KIT_ID がない");

/** document.fonts に登録された、読み込み済みの書体の名前。check() は一致する書体がないときも true を返すので使わない */
const loadedFamilies = (page: import("@playwright/test").Page) =>
  page.evaluate(() =>
    [...document.fonts].filter((f) => f.status === "loaded").map((f) => f.family),
  );

for (const [path, family] of [
  ["/en", "din-2014-rounded-variable"],
  ["/en/download", "droog"],
  ["/ja", "fot-udmarugo-large-pr6n"],
] as const) {
  test(`${path} で ${family} を読み込む`, async ({ page }) => {
    // ページ全体の load は待たず、キットの応答と対象の書体の読み込みをそれぞれ確かめる
    const [kit] = await Promise.all([
      page.waitForResponse(`https://use.typekit.net/${kitId}.js`),
      page.goto(path, { waitUntil: "domcontentloaded" }),
    ]);
    // 200 以外は、キットの ID が違うか、キットが公開されていない
    expect(kit.status()).toBe(200);
    await expect
      .poll(async () => (await loadedFamilies(page)).map((f) => f.replaceAll('"', "")))
      .toContain(family);
  });
}
