import { expect, test } from "@playwright/test";

// Adobe Fonts のキットは、ビルド時に環境変数で渡したときだけ読み込む（`src/fonts.ts`）。未指定なら検証しない
const kitId = process.env.VITE_ADOBE_FONTS_KIT_ID;
test.skip(!kitId, "VITE_ADOBE_FONTS_KIT_ID がない");

/** `document.fonts` に登録された読み込み済みフォントファミリー名。`check()` は一致するフォントがないときも `true` を返すので使わない */
const loadedFamilies = (page: import("@playwright/test").Page) =>
  page.evaluate(() =>
    [...document.fonts].filter((f) => f.status === "loaded").map((f) => f.family),
  );

for (const [path, family] of [
  ["/en", "helvetica-lt-pro"],
  ["/en/download", "droog"],
  ["/ja", "hiragino-kaku-gothic-pron"],
] as const) {
  test(`${path} で ${family} を読み込む`, async ({ page }) => {
    // ページ全体の `load` は待たず、キットの応答と対象フォントの読み込みをそれぞれ確認する
    const [kit] = await Promise.all([
      page.waitForResponse(`https://use.typekit.net/${kitId}.js`),
      page.goto(path, { waitUntil: "domcontentloaded" }),
    ]);
    // 200以外は、キット ID の誤りかキット未公開
    expect(kit.status()).toBe(200);
    await expect
      .poll(async () => (await loadedFamilies(page)).map((f) => f.replaceAll('"', "")))
      .toContain(family);
  });
}
