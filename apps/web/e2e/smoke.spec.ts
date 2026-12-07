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

  test("cookie の言語を Accept-Language より優先する", async ({ request }) => {
    const res = await request.get("/download", {
      headers: { "Accept-Language": "ja", Cookie: "locale=en" },
      maxRedirects: 0,
    });
    expect(res.headers().location).toBe("/en/download");
  });

  test("末尾にスラッシュがある旧 URL も新しいページへ転送する", async ({ request }) => {
    const res = await request.get("/ja/features/?ref=x", { maxRedirects: 0 });
    expect(res.status()).toBe(308);
    expect(res.headers().location).toBe("/ja/about?ref=x");
  });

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
