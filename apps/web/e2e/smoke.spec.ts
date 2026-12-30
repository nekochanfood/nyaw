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

for (const path of ["/en", "/ja", "/en/about", "/ja/download", "/en/donate"]) {
  test(`${path} がエラーなく開く`, async ({ page }) => {
    const assertNoErrors = watchErrors(page);
    await gotoStill(page, path);
    await expect(page.locator("html")).toHaveAttribute("lang", path.slice(1, 3));
    await expect(page.getByRole("banner")).toBeVisible();
    await expect(page.getByRole("contentinfo")).toBeVisible();
    assertNoErrors();
  });
}

test("どのページも本文を角丸のカードで囲み、ブランドのページだけブランドのカードにする", async ({
  page,
}) => {
  const card = page.locator("div.frame-x[data-card]");
  await gotoStill(page, "/en");
  await expect(card).toHaveAttribute("data-brand");
  await expect(card.locator(".bubbles")).toBeVisible();
  await expect(card).not.toHaveCSS("border-bottom-left-radius", "0px");
  await expect(card).not.toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
  for (const path of ["/en/about", "/en/download", "/en/donate", "/en/docs"]) {
    await gotoStill(page, path);
    await expect(card).not.toHaveAttribute("data-brand");
    await expect(card).not.toHaveCSS("border-bottom-left-radius", "0px");
    // 標準のページのカードは、白い地
    await expect(card).toHaveCSS("background-color", "oklch(1 0 0)");
  }
});

test("メニューから、ダウンロード、寄付、ホームへ移る", async ({ page }) => {
  await gotoStill(page, "/en");
  for (const [name, url] of [
    ["Download", /\/en\/download$/],
    ["Donate", /\/en\/donate$/],
    ["Home", /\/en$/],
  ] as const) {
    await page.getByRole("button", { name: "Open menu" }).click();
    await page.getByRole("dialog").getByRole("link", { name }).click();
    await expect(page).toHaveURL(url);
  }
});

test("どのページも、カードは高さから作る 3:2 になり、幅が足りなければ画面の幅いっぱいになる", async ({
  page,
  isMobile,
}) => {
  test.skip(isMobile, "狭い画面では、どのページも画面の幅いっぱいになる");
  const width = () => page.locator("div.frame-x[data-card]").evaluate((el) => el.clientWidth);
  for (const path of ["/en", "/en/about", "/en/docs"]) {
    // 内側の高さは、画面の高さから、上の帯（4rem）と下の帯（8px）を除いた値
    await page.setViewportSize({ width: 1200, height: 900 });
    await gotoStill(page, path);
    // 3:2 の幅（884 × 1.5 = 1326）が、画面の幅から左右の帯（8px ずつ）を除いた幅（1184）に足りない。
    // gotoStill は load を待たないので、組み終わる前に一度だけ測らず、幅がそろうまで待つ
    await expect.poll(width, path).toBe(1184);
    // 画面の幅が足りれば 3:2。大きな画面でも、幅を上限では切らない
    await page.setViewportSize({ width: 1600, height: 900 });
    await expect.poll(width, path).toBe(1326);
    await page.setViewportSize({ width: 2560, height: 1000 });
    await expect.poll(width, path).toBe(1476);
  }
});

test("head に SEO と OGP のタグがある", async ({ page, baseURL }) => {
  await gotoStill(page, "/ja/download");
  await expect(page).toHaveTitle("ダウンロード / nyaw");
  await expect(page.locator('meta[name="theme-color"]')).toHaveAttribute("content", "#000000");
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
  test.skip(!!isMobile, "メニューのリンクに乗せる操作はデスクトップで確かめる");
  await gotoStill(page, "/en");
  await page.getByRole("button", { name: "Open menu" }).click();
  // 目次を返すサーバー関数（getDocsPage）の応答
  const preloaded = page.waitForResponse((r) => r.url().includes("/_serverFn/") && r.ok());
  await page
    .getByRole("dialog")
    .getByRole("navigation")
    .getByRole("link", { name: "Docs" })
    .hover();
  await preloaded;
  await expect(page).toHaveURL(/\/en$/);
});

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

for (const locale of ["en", "ja"]) {
  test(`/${locale}/donate から開発者の GitHub Sponsors へ案内する`, async ({ page }) => {
    await gotoStill(page, `/${locale}/donate`);
    await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    await expect(page.getByRole("link", { name: /GitHub Sponsors/ })).toHaveAttribute(
      "href",
      "https://github.com/sponsors/nekochanfood",
    );
  });
}

test("サイトの外へのリンクは新しいタブで開き、そのことを示すアイコンが付く", async ({ page }) => {
  for (const path of ["/en", "/en/about", "/en/download", "/en/donate", "/en/docs/installation"]) {
    await gotoStill(page, path);
    await page.getByRole("button", { name: "Open menu" }).click();
    // 配布物のダウンロードはページを離れないので除く
    const links = page.locator('a[href^="http"]:not([href*="/releases/download/"])');
    await expect(links).not.toHaveCount(0);
    for (const link of await links.all()) {
      await expect(link).toHaveAttribute("target", "_blank");
      await expect(link.locator("svg title", { hasText: "Opens in a new tab" })).toHaveCount(1);
    }
  }
});
