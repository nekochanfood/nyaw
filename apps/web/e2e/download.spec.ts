import { expect, type Page, test } from "@playwright/test";

import type { Os, Releases } from "@/download/releases";
import { RELEASES_URL } from "@/links";
import { waitForShown } from "./helpers";

const assets = (channel: string) =>
  ["-setup.exe", ".deb", ".AppImage", ".rpm", ".pkg.tar.zst", ".tar.gz"].map((suffix) => ({
    name: "nyaw" + suffix,
    url: "/" + channel + suffix,
  }));

const stable = {
  tag: "v1.0.0",
  url: `${RELEASES_URL}/tag/v1.0.0`,
  assets: assets("stable"),
};
const nightly = {
  tag: "v1.1.0-beta.1",
  url: `${RELEASES_URL}/tag/v1.1.0-beta.1`,
  assets: assets("nightly"),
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
    await page.emulateMedia({ reducedMotion: motion, colorScheme: "dark" });
    await openDownload(page, "windows");
    await expect(page.locator(".download")).toHaveCSS("color-scheme", "light");
    await expect(page.getByRole("heading", { name: "Dive into freedom." })).toBeVisible();
    await expect(page.locator(".sun")).toBeInViewport();
    await expect(page.locator(".download-sky")).toHaveCSS("background-color", "rgb(239, 241, 245)");
    await page.emulateMedia({ colorScheme: "light", reducedMotion: motion });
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
    await expect(windows).toContainText("Download for Windows");
    await expect(windows.locator("time")).toHaveCount(0);
    const button = group.getByRole("button", { name: "Nightly" });
    await button.click();
    await expect(button).toHaveAttribute("aria-pressed", "true");
    await expect(page.getByRole("heading", { name: "Wanna try something new?" })).toBeVisible();
    await expect(page.locator("h1 [data-letter]").last()).toHaveCSS("opacity", "1");
    await expect.poll(offset).toBeLessThan(1);
    await expect(windows).toHaveAttribute("href", "/nightly-setup.exe");
    await expect(windows).toContainText(nightly.tag);
    await expect(page.locator(".download")).toHaveCSS("color-scheme", "dark");
    await expect(page.locator(".celestial").last()).toHaveCSS("opacity", "1");
    await expect(page.locator("[data-moon]")).toBeVisible();
    await expect(page.locator(".download-sky")).toHaveCSS("background-color", "rgb(48, 52, 70)");
    await expect
      .poll(() =>
        page
          .locator(".night")
          .evaluate(
            (el) =>
              el.getBoundingClientRect().left - el.parentElement!.getBoundingClientRect().left,
          ),
      )
      .toBeCloseTo(0);
    await expect(banner).toHaveCSS("color", headerColor);
    await expect(page.getByRole("link", { name: "Changelog" })).toHaveAttribute(
      "href",
      nightly.url,
    );
    const linux = page.getByRole("button", { name: "Linux", exact: true });
    const direction = () =>
      linux
        .locator("span")
        .last()
        .evaluate((el) => new DOMMatrix(getComputedStyle(el).transform).a);
    await linux.click();
    await expect.poll(direction).toBeCloseTo(-1);
    await expect(page.getByRole("menu")).toHaveCSS("background-color", "rgb(48, 52, 70)");
    await expect(page.getByRole("menuitem").first()).toHaveAttribute("href", "/nightly.AppImage");
    await page.keyboard.press("Escape");
    await expect.poll(direction).toBeCloseTo(1);
  });
}

test("見出しの途中で動きを減らすと、すべての文字が静止表示に戻る", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await openDownload(page, "windows");
  await page.getByRole("button", { name: "Nightly" }).click();
  await page.waitForFunction(() => {
    const letter = document.querySelector<HTMLElement>(".download-title [data-letter]");
    const opacity = Number(letter?.style.opacity);
    return opacity > 0 && opacity < 1;
  });
  await page.emulateMedia({ reducedMotion: "reduce" });
  const letters = page.locator(".download-title [data-letter]");
  await expect
    .poll(() =>
      letters.evaluateAll((elements) =>
        elements.every((letter) => {
          const style = getComputedStyle(letter);
          return style.opacity === "1" && style.transform === "none";
        }),
      ),
    )
    .toBe(true);
});

test("空が動いている途中で動きを減らすと、夜の位置で止まる", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await openDownload(page, "windows");
  await page.getByRole("button", { name: "Nightly" }).click();
  await page.waitForFunction(() => {
    const el = document.querySelector<HTMLElement>(".sky-panel.night")!;
    const offset = Number.parseFloat(el.style.transform.replace("translateX(", ""));
    return offset > 0 && offset < 100;
  });
  await page.emulateMedia({ reducedMotion: "reduce" });
  const night = page.locator(".sky-panel.night");
  const moon = page.locator(".celestial").last();
  await expect
    .poll(() => night.evaluate((el) => el.style.transform), { timeout: 400 })
    .toBe("translateX(0%)");
  await expect(moon).toHaveCSS("transform", "matrix(1, 0, 0, 1, 0, 0)");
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
      nightly,
    });
    await expect(page.getByText(`No downloads for ${missing} in this release`)).toBeVisible();
    await expect(
      page.getByRole(available === "Windows" ? "link" : "button", {
        name: `Download for ${available} ${release.tag}`,
      }),
    ).toBeVisible();
    await expect(page.getByText("No downloads for this release", { exact: true })).toHaveCount(0);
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

test("画面幅によらず窓は正方形で、広い建物ほど列が増える", async ({ page }) => {
  await openDownload(page, "windows");
  for (const [width, height] of [
    [390, 844],
    [1280, 720],
  ]) {
    await page.setViewportSize({ width, height });
    const buildings = await page.locator(".city-near [data-building]").evaluateAll((blocks) =>
      blocks.map((block) => {
        const windows = Array.from(block.querySelectorAll(".window"), (w) =>
          w.getBoundingClientRect(),
        );
        return {
          width: block.getBoundingClientRect().width,
          columns: new Set(windows.map((w) => w.left)).size,
          // Firefox では矩形の端を 1/60 px 単位で丸める。
          square: windows.every((w) => Math.abs(w.width - w.height) < 0.05),
        };
      }),
    );
    const sorted = buildings.sort((a, b) => a.width - b.width);
    expect(sorted.every((b) => b.square)).toBe(true);
    expect(sorted[0].columns).toBeLessThan(sorted.at(-1)!.columns);
    expect(sorted.every((b, i) => !i || b.columns >= sorted[i - 1].columns)).toBe(true);
  }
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

test("安定版の Linux でディストリビューション別に配布物を選べる", async ({ page }) => {
  await page.setViewportSize({ width: 568, height: 320 });
  await page.emulateMedia({ colorScheme: "dark" });
  await openDownload(page, "linux");
  const linux = page.getByRole("button", { name: /Download for Linux/ });
  await expect(linux).toContainText("Download for Linux");
  await expect(linux).toContainText(stable.tag);
  await linux.press("Enter");
  await expect(page.getByRole("menu")).toHaveCSS("background-color", "rgb(239, 241, 245)");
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

test("配布ファイルのない版でもバージョンと変更履歴を残す", async ({ page }) => {
  const empty = { ...stable, assets: [] };
  await openDownload(page, "windows", { stable: empty, nightly: empty });
  const main = page.getByRole("main");
  await expect(main.getByText("No downloads for this release")).toBeVisible();
  await expect(main.getByText(stable.tag)).toBeVisible();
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
