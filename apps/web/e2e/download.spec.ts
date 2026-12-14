import { expect, type Page, test } from "@playwright/test";

import type { Os, Releases } from "@/download/releases";
import { RELEASES_URL } from "@/links";
import { waitForShown } from "./helpers";

const stable = {
  tag: "v1.0.0",
  date: "2026-11-27T18:00:00Z",
  url: `${RELEASES_URL}/tag/v1.0.0`,
  assets: [{ name: "nyaw-setup.exe", url: "/stable-setup.exe" }],
};
const nightly = {
  ...stable,
  tag: "v1.1.0-beta.1",
  url: `${RELEASES_URL}/tag/v1.1.0-beta.1`,
  assets: [
    { name: "nyaw-setup.exe", url: "/nightly-setup.exe" },
    { name: "nyaw.deb", url: "/nightly.deb" },
    { name: "nyaw.AppImage", url: "/nightly.AppImage" },
    { name: "nyaw.rpm", url: "/nightly.rpm" },
    { name: "nyaw.pkg.tar.zst", url: "/nightly.pkg.tar.zst" },
    { name: "nyaw.tar.gz", url: "/nightly.tar.gz" },
  ],
};

// GitHub の配布状況に依存しないよう、ページを移るときの getDownloads の応答を置き換える
async function openDownload(page: Page, os: Os, releases: Releases | null = { stable, nightly }) {
  await page.route("**/_serverFn/**", (route) =>
    route.fulfill({ json: { result: { os, releases } } }),
  );
  await page.goto("/en/support", { waitUntil: "domcontentloaded" });
  await page.locator("html[data-hydrated]").waitFor({ state: "attached" });
  await expect(page.locator("[data-page]")).toHaveCSS("opacity", "1");
  await page.getByRole("contentinfo").getByRole("link", { name: "Download" }).press("Enter");
  await waitForShown(page, "/download");
  await expect(page.locator("[data-page]")).toHaveCSS("opacity", "1");
}

test.use({ reducedMotion: "reduce" });

for (const motion of ["no-preference", "reduce"] as const) {
  test(`チャンネルを替えると、選択の地とダウンロード先が切り替わる (${motion})`, async ({
    page,
  }) => {
    await page.emulateMedia({ reducedMotion: motion });
    await openDownload(page, "windows");
    await expect(page.locator(".download")).toHaveCSS("color-scheme", "light");
    await expect(page.locator("[data-moon]")).toHaveCount(0);
    const banner = page.getByRole("banner");
    const headerColor = await banner.evaluate((el) => getComputedStyle(el).color);
    const group = page.getByRole("group", { name: "Release channel" });
    // 書体の読み込みで幅が変わっても、選択の地はその時点のボタンの両端にそろう
    const offset = () =>
      group.evaluate((el) => {
        const indicator = el.querySelector("span[aria-hidden]")!.getBoundingClientRect();
        const selected = el.querySelector('[aria-pressed="true"]')!.getBoundingClientRect();
        return Math.max(
          Math.abs(indicator.left - selected.left),
          Math.abs(indicator.right - selected.right),
        );
      });
    await expect.poll(offset).toBeLessThan(1);
    const windows = page.getByRole("link", { name: /Download for Windows/ });
    await expect(windows).toHaveAttribute("href", "/stable-setup.exe");
    await expect(windows).toContainText(stable.tag);
    await expect(windows.locator("time")).toHaveAttribute("datetime", stable.date);
    const button = group.getByRole("button", { name: "Nightly" });
    await button.click();
    await expect(button).toHaveAttribute("aria-pressed", "true");
    await expect.poll(offset).toBeLessThan(1);
    await expect(windows).toHaveAttribute("href", "/nightly-setup.exe");
    await expect(windows).toContainText(nightly.tag);
    await expect(page.locator(".download")).toHaveCSS("color-scheme", "dark");
    await expect(page.locator("[data-moon]")).toBeVisible();
    await expect(banner).toHaveCSS("color", headerColor);
    await expect(page.getByRole("link", { name: "Changelog" })).toHaveAttribute(
      "href",
      nightly.url,
    );
    await page.getByRole("button", { name: "Other platforms" }).click();
    await expect(page.getByRole("menuitem").first()).toHaveAttribute("href", "/nightly.AppImage");
  });
}

test("途中で動きを減らす設定にしても、街並みと操作欄は表示する", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.goto("/en/support", { waitUntil: "domcontentloaded" });
  await expect(page.locator("[data-page]")).toHaveCSS("opacity", "1");
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.getByRole("contentinfo").getByRole("link", { name: "Download" }).click();
  await waitForShown(page, "/download");
  await expect(page.locator(".streets").first()).toHaveCSS("transform", "none");
  await expect(page.locator("[data-arrive]").first()).toHaveCSS("opacity", "1");
});

test("奥より手前の街が速く流れ、ボタンを押すと丸が上がる", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await openDownload(page, "windows");
  const distance = () =>
    page.locator(".streets").evaluateAll((layers) => {
      const [far, near] = layers.map((el) => el.getBoundingClientRect().left);
      return far - near;
    });
  await expect.poll(distance).toBeGreaterThan(1);
  const button = page.getByRole("link", { name: /Download for Windows/ });
  await page.route("**/stable-setup.exe", (route) => route.fulfill({ status: 204 }));
  // ホバーしていない状態で押しても反応する
  const offset = () =>
    button.evaluate(
      (el) => el.firstElementChild!.getBoundingClientRect().top - el.getBoundingClientRect().top,
    );
  const before = await offset();
  await button.press("Enter");
  await expect.poll(offset).toBeLessThan(before - 12);
});

test("安定版に Linux 版がなければ、ナイトリーの形式をその場で選べる", async ({ page }) => {
  await page.setViewportSize({ width: 568, height: 320 });
  await openDownload(page, "linux");
  await page.getByRole("button", { name: "Other platforms" }).press("Enter");
  await page.getByRole("menuitem", { name: "Linux on Nightly" }).press("Enter");
  const linux = page.getByRole("button", { name: /Download for Linux/ });
  await expect(linux).toContainText(nightly.tag);
  const formats = page.getByRole("menuitem");
  await expect(formats).toHaveText(["AppImage", ".deb", ".rpm", ".pkg.tar.zst", ".tar.gz"]);
  await expect(formats.first()).toHaveAttribute("href", "/nightly.AppImage");
  await expect(page.getByRole("menu")).toBeInViewport({ ratio: 1 });
  await page.keyboard.press("End");
  await expect(formats.last()).toBeFocused();
  await expect(formats.last()).toBeInViewport({ ratio: 1 });
  await page.keyboard.press("Escape");
  await expect(linux).toBeFocused();
});

test("横向きの狭い画面でも、ヘッダーとダウンロードボタンが収まる", async ({ page }) => {
  await page.setViewportSize({ width: 844, height: 390 });
  await openDownload(page, "windows");
  await expect(page.getByRole("button", { name: "Open menu" })).toBeVisible();
  await expect(page.getByRole("link", { name: /Download for Windows/ })).toBeInViewport({
    ratio: 1,
  });
});

test("配布ファイルのない版でも公開日と変更履歴を残す", async ({ page }) => {
  const empty = { ...stable, assets: [] };
  await openDownload(page, "windows", { stable: empty, nightly: empty });
  const main = page.getByRole("main");
  await expect(main.getByText("No downloads for this release")).toBeVisible();
  await expect(main.locator("time")).toHaveAttribute("datetime", stable.date);
  await expect(main.getByRole("link", { name: "Changelog" })).toHaveAttribute("href", stable.url);
});

test("取得できないときも GitHub とインストール手順へ進める", async ({ page }) => {
  await openDownload(page, "windows", null);
  const main = page.getByRole("main");
  await expect(main.getByRole("group")).toHaveCount(0);
  await expect(main.getByRole("link", { name: "Download from GitHub" })).toHaveAttribute(
    "href",
    RELEASES_URL,
  );
  await expect(main.getByRole("link", { name: "Installation guide" })).toHaveAttribute(
    "href",
    "/en/docs/installation",
  );
});
