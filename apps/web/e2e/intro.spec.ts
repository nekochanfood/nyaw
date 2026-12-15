import { expect, test } from "@playwright/test";

import { watchErrors } from "./helpers";

test("ページのハイドレーションが再生より遅れても、イントロのロゴは置き場所へ移る", async ({
  page,
  browserName,
}) => {
  // ヘッダーがなくなって、ルートのハイドレーションの後に残る仕事が減った。Firefox は同じタスクの中でページまで
  // ハイドレーションしきるので、MessagePort を止めても遅らせられない（Chromium と WebKit は遅らせられる）
  test.skip(
    browserName === "firefox",
    "Firefox では、ページのハイドレーションを遅らせる状況を作れない",
  );
  const assertNoErrors = watchErrors(page);
  // React は処理の続きを MessagePort で予約する。ルートのハイドレーションが終わった時点でこれを止めて、
  // 後回しにされるページ（置き場所のある Suspense の中）のハイドレーションを遅らせる
  await page.addInitScript(() => {
    const post = MessagePort.prototype.postMessage;
    const held: (() => void)[] = [];
    let holding = false;
    MessagePort.prototype.postMessage = function (this: MessagePort, ...args: unknown[]) {
      const send = () => Reflect.apply(post, this, args);
      if (holding) held.push(send);
      else send();
    };
    const observer = new MutationObserver(() => {
      if (!("hydrated" in document.documentElement.dataset)) return;
      observer.disconnect();
      holding = true;
    });
    observer.observe(document, { subtree: true, attributeFilter: ["data-hydrated"] });
    Object.assign(window, {
      releaseScheduler: () => {
        holding = false;
        for (const send of held.splice(0)) send();
      },
    });
  });
  await page.goto("/en");
  await page.locator("[data-intro-ready]").waitFor({ state: "attached" });
  // 置き場所がまだハイドレーションされていないこと（この状況を作れていること）を確かめる
  expect(
    await page
      .locator("[data-intro-static]")
      .evaluate((el) => Object.keys(el).some((k) => k.startsWith("__reactFiber"))),
  ).toBe(false);
  await page.evaluate(() => (window as unknown as { releaseScheduler(): void }).releaseScheduler());

  await expect(page.locator("[data-page] [data-intro-ready] .intro-hit.tail")).toBeAttached();
  // イントロの残りを待つ。描画の遅い環境（ヘッドレスの WebKit）では、並列で流すと標準の期限を超える
  await expect(page.locator("#loading-screen")).toBeHidden({ timeout: 20_000 });
  assertNoErrors();
});

test("別のページからランディングページへ移ったときは、塗り替えを見せず、はじめからブランドの色にする", async ({
  page,
}) => {
  // イントロの確認は Adobe Fonts の応答を待たない（書体は fonts.spec.ts で確かめる）
  await page.route("https://use.typekit.net/*.js", (route) => route.abort());
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.goto("/en/docs", { waitUntil: "domcontentloaded" });
  await page.locator("html[data-hydrated][data-header-ready]").waitFor({ state: "attached" });
  const root = page.locator("html");
  await page.getByRole("button", { name: "Open menu" }).click();
  await page.getByRole("link", { name: "Home" }).click();
  await expect(page).toHaveURL(/\/en\/?$/);
  // 再生の始めから、地の色はブランドの色で、塗り替えは進めない
  await expect(root).toHaveAttribute("data-brand-in", "");
  await expect(root).not.toHaveAttribute("data-brand-wiping", "");
});
