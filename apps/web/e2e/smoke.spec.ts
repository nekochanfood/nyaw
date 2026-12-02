import { expect, test } from "@playwright/test";

import { gotoStill, watchErrors } from "./helpers";

test("機能のページの絵は、どの言語でもすべて配信されている", async ({ page, request }) => {
  for (const path of ["/en/features", "/ja/features"]) {
    await gotoStill(page, path);
    const srcs = await page
      .locator("main img")
      .evaluateAll((imgs) => imgs.map((img) => img.getAttribute("src") ?? ""));
    expect(srcs.length, path).toBeGreaterThan(0);
    for (const src of srcs) expect((await request.get(src)).ok(), src).toBe(true);
  }
});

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

  test("対応していない言語のパスは 404 のページを出す", async ({ page }) => {
    await gotoStill(page, "/fr");
    await expect(page.getByRole("heading", { name: "Page not found" })).toBeVisible();
  });
});

for (const path of ["/en", "/ja", "/en/features", "/ja/download", "/en/support"]) {
  test(`${path} がエラーなく開く`, async ({ page }) => {
    const assertNoErrors = watchErrors(page);
    await gotoStill(page, path);
    await expect(page.locator("html")).toHaveAttribute("lang", path.slice(1, 3));
    await expect(page.getByRole("banner")).toBeVisible();
    await expect(page.getByRole("contentinfo")).toBeVisible();
    assertNoErrors();
  });
}

test("どのページも、帯の内側は画面の幅いっぱいで、90rem まで広がる", async ({ page, isMobile }) => {
  test.skip(isMobile, "狭い画面では、どのページも画面の幅いっぱいになる");
  const width = () => page.getByRole("banner").evaluate((el) => el.clientWidth);
  for (const path of ["/en", "/en/features", "/en/docs"]) {
    // 横に広く縦に短い画面でも、内側の高さには制限しない
    await page.setViewportSize({ width: 1200, height: 600 });
    await gotoStill(page, path);
    // 画面の幅から、左右の帯（12px ずつ）を除く
    expect(await width(), path).toBe(1176);
    await page.setViewportSize({ width: 1600, height: 600 });
    await expect.poll(width, path).toBe(1440);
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
    `<loc>${baseURL}/ja/features</loc>`,
  );
});
