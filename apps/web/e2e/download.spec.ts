import { expect, type Page, test } from "@playwright/test";

import type { Os, Releases } from "@/download/releases";
import { RELEASES_URL } from "@/links";
import { waitForShown } from "./helpers";

const stable = {
  tag: "v1.0.0",
  assets: ["-setup.exe", ".deb", ".AppImage", ".rpm", ".pkg.tar.zst", ".tar.gz"].map((suffix) => ({
    name: "nyaw" + suffix,
    url: "/stable" + suffix,
  })),
};

// GitHub の配布状況に依存しないよう、ページ遷移時の `getDownloads` の応答を差し替える
async function openDownload(page: Page, os: Os, releases: Releases | null = { stable }) {
  await page.route("**/_serverFn/**", (route) =>
    route.fulfill({ json: { result: { os, releases } } }),
  );
  await page.goto("/en/donate", { waitUntil: "domcontentloaded" });
  await page.locator("html[data-hydrated]").waitFor({ state: "attached" });
  await expect(page.locator("[data-page]")).toHaveCSS("opacity", "1");
  await page.getByRole("contentinfo").getByRole("link", { name: "Download" }).press("Enter");
  await waitForShown(page, "/download");
  await expect(page.locator("[data-page]")).toHaveCSS("opacity", "1");
}

test.use({ reducedMotion: "reduce" });

test("ダウンロードページは安定版の配布物を表示する", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "light" });
  await openDownload(page, "windows");
  await expect(page.getByRole("heading", { name: "Dive into freedom." })).toBeVisible();
  const windows = page.getByRole("link", { name: "Download for Windows" });
  await expect(windows).toHaveAttribute("href", "/stable-setup.exe");
  const linux = page.getByRole("button", { name: "Download for Linux" });
  const top = async (el: typeof windows) => (await el.boundingBox())!.y;
  // 閲覧者の OS のボタンを、狭い画面では上に、広い画面では下（リンクのすぐ上）に置く
  await page.setViewportSize({ width: 390, height: 844 });
  expect(await top(windows)).toBeLessThan(await top(linux));
  await page.setViewportSize({ width: 1280, height: 720 });
  expect(await top(windows)).toBeGreaterThan(await top(linux));
  // ボタンが右下にあるので、メニューは上に開く
  await linux.click();
  await expect(page.getByRole("menu")).toHaveAttribute("data-side", "top");
  await expect(page.getByRole("menuitem").first()).toHaveAttribute("href", "/stable.AppImage");
});

test("安定版がないときは GitHub に案内する", async ({ page }) => {
  await openDownload(page, "windows", { stable: null });
  await expect(page.getByRole("link", { name: "Download from GitHub" })).toHaveAttribute(
    "href",
    RELEASES_URL,
  );
  await expect(page.getByRole("main").getByText("No downloads for this release")).toBeVisible();
});

for (const available of ["Windows", "Linux"] as const) {
  const missing = available === "Windows" ? "Linux" : "Windows";
  test(`${missing} の配布物だけがないとき、案内を表示する`, async ({ page }) => {
    const release = {
      ...stable,
      assets: stable.assets.filter(
        (asset) => asset.name.endsWith(".exe") === (available === "Windows"),
      ),
    };
    await openDownload(page, available === "Windows" ? "linux" : "windows", {
      stable: release,
    });
    await expect(page.getByText(`No downloads for ${missing} in this release`)).toBeVisible();
    await expect(
      page.getByRole(available === "Windows" ? "link" : "button", {
        name: `Download for ${available}`,
      }),
    ).toBeVisible();
    await expect(page.getByText("No downloads for this release", { exact: true })).toHaveCount(0);
  });
}

test("安定版の Linux でディストリビューション別に配布物を選べる", async ({ page }) => {
  await page.setViewportSize({ width: 568, height: 320 });
  await page.emulateMedia({ colorScheme: "light" });
  await openDownload(page, "linux");
  const linux = page.getByRole("button", { name: "Download for Linux" });
  const windows = page.getByRole("link", { name: "Download for Windows" });
  await expect(windows).toHaveAttribute("href", "/stable-setup.exe");
  await linux.press("Enter");
  const formats = page.getByRole("menuitem");
  await expect(formats).toHaveText([
    "AppImage",
    /Debian.*Ubuntu.*\.deb/,
    /Fedora.*\.rpm/,
    /Arch Linux.*\.pkg\.tar\.zst/,
    /Archive.*\.tar\.gz/,
  ]);
  await expect(formats.first()).toHaveAttribute("href", "/stable.AppImage");
  await expect(formats.nth(1)).toHaveAttribute("href", "/stable.deb");
  // 位置が小数になると、全体が見えていても比率は1をわずかに下回る
  await expect(page.getByRole("menu")).toBeInViewport({ ratio: 0.99 });
  await page.keyboard.press("End");
  await expect(formats.last()).toBeFocused();
  await expect(formats.last()).toBeInViewport({ ratio: 0.99 });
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

test("配布ファイルのない版でもリリース一覧へのリンクを残す", async ({ page }) => {
  const empty = { ...stable, assets: [] };
  await openDownload(page, "windows", { stable: empty });
  const main = page.getByRole("main");
  await expect(main.getByText("No downloads for this release")).toBeVisible();
  await expect(main.getByRole("link", { name: "All releases" })).toHaveAttribute(
    "href",
    RELEASES_URL,
  );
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
