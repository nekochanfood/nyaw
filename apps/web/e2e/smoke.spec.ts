import { expect, test } from "@playwright/test";

import { gotoStill, watchErrors } from "./helpers";

test.describe("言語の振り分け", () => {
  test("ルートは Accept-Language の言語へ転送する", async ({ request }) => {
    const res = await request.get("/", {
      headers: { "Accept-Language": "ja-JP,ja;q=0.9" },
      maxRedirects: 0,
    });
    expect(res.status()).toBe(308);
    expect(res.headers().location).toBe("/ja");
  });

  test("Accept-Language の * は明示的に拒否された言語を選ばない", async ({ request }) => {
    const res = await request.get("/", {
      headers: { "Accept-Language": "en;q=0, *;q=0.5" },
      maxRedirects: 0,
    });
    expect(res.status()).toBe(308);
    expect(res.headers().location).toBe("/ja");
  });

  test("cookie の言語を Accept-Language より優先する", async ({ request }) => {
    const res = await request.get("/download", {
      headers: { "Accept-Language": "ja", Cookie: "locale=en" },
      maxRedirects: 0,
    });
    expect(res.headers().location).toBe("/en/download");
  });

  for (const [path, location, negotiates] of [
    ["/ja/features/?ref=x", "/ja/about?ref=x", false],
    ["/jp/features/?ref=x", "/ja/about?ref=x", false],
    ["/features?ref=x", "/en/about?ref=x", true],
    ["/ja/features//?ref=x", "/ja/about?ref=x", false],
    ["/jp/features//?ref=x", "/ja/about?ref=x", false],
    ["/features//?ref=x", "/en/about?ref=x", true],
  ] as const) {
    test(`旧 URL ${path} は新しいページへ直接転送する`, async ({ request }) => {
      const res = await request.get(path, {
        headers: { "Accept-Language": "ja", Cookie: "locale=en" },
        maxRedirects: 0,
      });
      expect(res.status()).toBe(308);
      expect(res.headers().location).toBe(location);
      const vary = (res.headers().vary ?? "").toLowerCase().split(/,\s*/);
      expect(vary.includes("cookie")).toBe(negotiates);
      expect(vary.includes("accept-language")).toBe(negotiates);
    });
  }

  test("対応していない言語のパスは 404 のページを出す", async ({ page }) => {
    await gotoStill(page, "/fr");
    await expect(page.getByRole("heading", { name: "Page not found" })).toBeVisible();
  });
});

for (const path of ["/en", "/ja", "/en/about", "/ja/download", "/en/support"]) {
  test(`${path} がエラーなく開く`, async ({ page }) => {
    const assertNoErrors = watchErrors(page);
    await gotoStill(page, path);
    await expect(page.locator("html")).toHaveAttribute("lang", path.slice(1, 3));
    await expect(page.getByRole("banner")).toBeVisible();
    await expect(page.getByRole("contentinfo")).toBeVisible();
    assertNoErrors();
  });
}

test("角丸のカードに本文を収めるのは、ランディングページだけにする", async ({ page }) => {
  const card = page.locator("div.frame-x[data-card]");
  await gotoStill(page, "/en");
  await expect(card).toHaveCSS("border-bottom-left-radius", "24px");
  await expect(card).not.toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
  for (const path of ["/en/about", "/en/download", "/en/support", "/en/docs"]) {
    await gotoStill(page, path);
    // 本文の箱は地も角丸も持たず、ページ全体の地がそのまま見える
    await expect(card).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
    await expect(card).toHaveCSS("border-bottom-left-radius", "0px");
    // 画面に固定した帯も、角丸の枠ではなく上辺の覆いだけにする
    await expect(page.locator("[data-frame-band]")).toHaveCSS("border-top-left-radius", "0px");
  }
});

test("ランディングページから移ると、角丸のカードがなくなり、戻るとカードが戻る", async ({
  page,
  isMobile,
}) => {
  test.skip(isMobile, "狭い画面のヘッダーのリンクはメニューの中にある");
  await gotoStill(page, "/en");
  const card = page.locator("div.frame-x[data-card]");
  await page.getByRole("banner").getByRole("link", { name: "Download" }).click();
  await expect(page).toHaveURL(/\/en\/download$/);
  await expect(card).toHaveCSS("border-bottom-left-radius", "0px");
  await page.getByRole("banner").getByRole("link").first().click();
  await expect(page).toHaveURL(/\/en$/);
  await expect(card).toHaveCSS("border-bottom-left-radius", "24px");
});

test("どのページも、帯の内側は高さから作る 3:2 になり、幅が足りなければ画面の幅いっぱいになる", async ({
  page,
  isMobile,
}) => {
  test.skip(isMobile, "狭い画面では、どのページも画面の幅いっぱいになる");
  const width = () => page.getByRole("banner").evaluate((el) => el.clientWidth);
  for (const path of ["/en", "/en/about", "/en/docs"]) {
    // 内側の高さは、画面の高さから、上の帯（4rem）と下の帯（12px）を除いた値
    await page.setViewportSize({ width: 1200, height: 900 });
    await gotoStill(page, path);
    // 3:2 の幅（824 × 1.5 = 1236）が、画面の幅から左右の帯（12px ずつ）を除いた幅（1176）に足りない
    expect(await width(), path).toBe(1176);
    // 画面の幅が足りれば 3:2。大きな画面でも、幅を上限では切らない
    await page.setViewportSize({ width: 1600, height: 900 });
    await expect.poll(width, path).toBe(1236);
    await page.setViewportSize({ width: 2560, height: 1000 });
    await expect.poll(width, path).toBe(1386);
  }
});

test("head に SEO と OGP のタグがある", async ({ page, baseURL }) => {
  await gotoStill(page, "/ja/download");
  await expect(page).toHaveTitle("ダウンロード / nyaw");
  await expect(page.locator('link[rel="canonical"]')).toHaveAttribute(
    "href",
    `${baseURL}/ja/download`,
  );
  await expect(page.locator('link[hreflang="en"]')).toHaveAttribute(
    "href",
    `${baseURL}/en/download`,
  );
});

test("robots.txt と sitemap.xml を返す", async ({ request, baseURL }) => {
  expect(await (await request.get("/robots.txt")).text()).toContain(
    `Sitemap: ${baseURL}/sitemap.xml`,
  );
  expect(await (await request.get("/sitemap.xml")).text()).toContain(
    `<loc>${baseURL}/ja/about</loc>`,
  );
});

test("リンクに乗せると、移る前にドキュメントを先に読み込む", async ({ page, isMobile }) => {
  test.skip(!!isMobile, "ヘッダーのリンクは、狭い画面では出ない");
  await gotoStill(page, "/en");
  // 目次を返すサーバー関数（getDocsPage）の応答
  const preloaded = page.waitForResponse((r) => r.url().includes("/_serverFn/") && r.ok());
  await page.locator("header nav").getByRole("link", { name: "Docs" }).hover();
  await preloaded;
  await expect(page).toHaveURL(/\/en$/);
});

for (const motion of ["no-preference", "reduce"] as const) {
  test(`Download のチャンネル切り替えで選択の地が移る (${motion})`, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: motion });
    await page.goto("/en/download", { waitUntil: "domcontentloaded" });
    await page.locator("html[data-hydrated]").waitFor({ state: "attached" });
    const group = page.getByRole("group", { name: "Release channel" });
    const indicator = group.locator("span[aria-hidden]");
    const initial = (await indicator.boundingBox())!;
    const nightly = group.getByRole("button", { name: "Nightly" });
    await nightly.click();
    await expect(nightly).toHaveAttribute("aria-pressed", "true");
    await expect
      .poll(async () => Math.round((await indicator.boundingBox())!.x - initial.x))
      .toBe(Math.round(initial.width));
  });
}

test("About のスクロールの地は動きを減らす設定では表示しない", async ({ page }) => {
  await gotoStill(page, "/en/about");
  const fade = page.locator(".scroll-fade");
  await page.evaluate(() => window.scrollTo({ top: 100, behavior: "instant" }));
  await expect.poll(() => page.evaluate(() => window.scrollY)).toBeGreaterThan(48);
  await expect(fade).toHaveCSS("opacity", "0");
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await expect(fade).toHaveCSS("opacity", "1");
  await expect(fade).toHaveCSS("animation-name", "none");
});
