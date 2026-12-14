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

// GitHub の配布状況に依存しないよう、ページを移るときの getDownloads の応答を置き換える
async function openDownload(page: Page, os: Os, releases: Releases | null = { stable }) {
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

test("ダウンロードページは安定版の配布物を表示する", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "light" });
  await openDownload(page, "windows");
  const heading = page.getByRole("heading", { name: "Dive into freedom." });
  await expect(heading).toBeVisible();
  await expect(heading.locator("[data-letter]").first()).toHaveCSS("font-family", /droog/);
  await expect(heading.locator("[data-letter]").first()).toHaveCSS("font-weight", "900");
  await expect(page.locator(".download-sky")).toHaveCSS("background-color", "rgb(239, 241, 245)");
  await expect(page.locator(".download-sky")).toHaveCSS("mask-image", "none");
  const windows = page.getByRole("link", { name: /Download for Windows/ });
  await expect(windows).toHaveAttribute("href", "/stable-setup.exe");
  await expect(windows).toContainText(stable.tag);
  await expect(windows).toContainText("Download for Windows");
  await expect(windows.locator("time")).toHaveCount(0);
  await expect(page.getByRole("group", { name: "Release channel" })).toHaveCount(0);
  await expect(page.getByRole("link", { name: "Changelog" })).toHaveCount(0);
  const linux = page.getByRole("button", { name: "Linux", exact: true });
  await expect(windows).toHaveCSS(
    "background-color",
    await linux.evaluate((el) => getComputedStyle(el).backgroundColor),
  );
  const direction = () =>
    linux
      .locator("span")
      .last()
      .evaluate((el) => new DOMMatrix(getComputedStyle(el).transform).a);
  await linux.click();
  // メニューはクリックの後に挿入されて位置が決まるので、出るまで待ってから測る
  await expect(page.getByRole("menu")).toBeVisible();
  const centers = () =>
    page.locator(".download-action, .download-platform, .linux-menu").evaluateAll((els) =>
      els.map((el) => {
        const { x, width } = el.getBoundingClientRect();
        return x + width / 2;
      }),
    );
  await expect.poll(async () => (await centers()).length).toBe(3);
  await expect
    .poll(async () => {
      const xs = await centers();
      return Math.max(...xs) - Math.min(...xs);
    })
    .toBeLessThan(1);
  await expect.poll(direction).toBeCloseTo(-1);
  await expect(page.getByRole("menuitem").first()).toHaveAttribute("href", "/stable.AppImage");
  await page.keyboard.press("Escape");
  await expect.poll(direction).toBeCloseTo(1);
});

test("安定版がないときは GitHub に案内する", async ({ page }) => {
  await openDownload(page, "windows", { stable: null });
  await expect(page.getByRole("link", { name: "Download from GitHub" })).toHaveAttribute(
    "href",
    RELEASES_URL,
  );
  await expect(page.getByRole("main").getByText("No downloads for this release")).toBeVisible();
});

for (const colorScheme of ["light", "dark"] as const) {
  test(`直接開くと空が広がり、${colorScheme === "light" ? "雲" : "星"}が一つずつ現れる`, async ({
    page,
  }) => {
    await page.emulateMedia({ colorScheme, reducedMotion: "no-preference" });
    await page.goto("/en/download", { waitUntil: "domcontentloaded" });
    const sky = page.locator(".download-sky");
    await page.waitForFunction(
      (selector) => {
        const sky = document.querySelector<HTMLElement>(".download-sky");
        if (!sky || !(Number(sky.style.getPropertyValue("--wipe")) > 0)) return false;
        if (getComputedStyle(sky).maskImage === "none") return false;
        const [first, second, third] = document.querySelectorAll<HTMLElement>(selector);
        return (
          Number(first.style.opacity) > Number(second.style.opacity) &&
          Number(second.style.opacity) > Number(third.style.opacity)
        );
      },
      colorScheme === "light" ? ".clouds svg" : ".stars i",
    );
    await expect(sky).toHaveCSS("mask-image", "none");
    await expect(page.locator("[data-card] > .bubbles")).toHaveCount(0);
  });
}

test("見出しの途中で動きを減らすと、すべての文字が静止表示に戻る", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await openDownload(page, "windows");
  await page.waitForFunction(() => {
    return Array.from(document.querySelectorAll<HTMLElement>(".download-title [data-letter]")).some(
      (letter) => Number(letter.style.opacity) > 0 && Number(letter.style.opacity) < 1,
    );
  });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect
    .poll(() =>
      page.locator(".download-title [data-letter]").evaluateAll((letters) =>
        letters.every((letter) => {
          const style = getComputedStyle(letter);
          return style.opacity === "1" && style.transform === "none";
        }),
      ),
    )
    .toBe(true);
});

test("ダウンロードページはサイトのテーマに従い、ダークでは雲の代わりに星を表示する", async ({
  page,
}) => {
  await page.emulateMedia({ colorScheme: "dark" });
  await openDownload(page, "windows");
  await expect(page.locator(".download-sky")).toHaveCSS("background-color", "rgb(48, 52, 70)");
  await expect(page.locator(".stars i").first()).not.toHaveCSS(
    "background-color",
    "rgba(0, 0, 0, 0)",
  );
  const stars = await page.locator(".stars > div:first-child i").evaluateAll((items) =>
    items.map((item) => {
      const { backgroundColor, clipPath } = getComputedStyle(item);
      return { backgroundColor, clipPath };
    }),
  );
  expect(
    stars.every(({ backgroundColor }) =>
      ["rgb(255, 223, 149)", "rgb(255, 255, 255)"].includes(backgroundColor),
    ),
  ).toBe(true);
  // 丸と四芒星、五芒星だけを使う。
  const vertices = stars.map(({ clipPath }) =>
    clipPath === "none" ? 0 : clipPath.split(",").length,
  );
  expect(new Set(vertices)).toEqual(new Set([0, 8, 10]));
  await expect(page.locator(".clouds svg").first()).toHaveCSS("fill", "rgba(0, 0, 0, 0)");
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

test("奥より手前の街が速く流れ、配布ボタンは押すと縮んで戻る", async ({ page }) => {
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
  const scale = () => button.evaluate((el) => new DOMMatrix(getComputedStyle(el).transform).a);
  await button.press("Enter");
  await expect.poll(scale).toBeLessThan(1);
  await expect.poll(scale).toBe(1);
});

test("安定版の Linux でディストリビューション別に配布物を選べる", async ({ page }) => {
  await page.setViewportSize({ width: 568, height: 320 });
  await page.emulateMedia({ colorScheme: "light" });
  await openDownload(page, "linux");
  const linux = page.getByRole("button", { name: /Download for Linux/ });
  await expect(linux).toContainText("Download for Linux");
  await expect(linux).toContainText(stable.tag);
  const windows = page.getByRole("link", { name: "Download for Windows" });
  await expect(windows).toHaveAttribute("href", "/stable-setup.exe");
  await expect(windows.locator("svg")).toHaveCount(2);
  await linux.press("Enter");
  await expect(page.getByRole("menu")).toHaveCSS("background-color", "rgb(239, 241, 245)");
  await page.emulateMedia({ colorScheme: "dark" });
  await expect(page.getByRole("menu")).toHaveCSS("background-color", "rgb(48, 52, 70)");
  await expect(page.getByRole("menu")).toHaveCSS("color", "rgb(198, 208, 245)");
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

test("配布ファイルのない版でもバージョンとリリース一覧へのリンクを残す", async ({ page }) => {
  const empty = { ...stable, assets: [] };
  await openDownload(page, "windows", { stable: empty });
  const main = page.getByRole("main");
  await expect(main.getByText("No downloads for this release")).toBeVisible();
  await expect(main.getByText(stable.tag)).toBeVisible();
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
