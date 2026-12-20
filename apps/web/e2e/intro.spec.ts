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
  // 後回しにされるページ（置き場所のある Suspense の中）のハイドレーションを遅らせる。終わった印（data-hydrated）は
  // 予約する時点で見る（MutationObserver で知らせを待つと、知らせが届くまでの予約が止まらずに通り、ページまで
  // ハイドレーションされることがある）
  await page.addInitScript(() => {
    const post = MessagePort.prototype.postMessage;
    const held: (() => void)[] = [];
    let released = false;
    MessagePort.prototype.postMessage = function (this: MessagePort, ...args: unknown[]) {
      const send = () => Reflect.apply(post, this, args);
      if (!released && document.documentElement && "hydrated" in document.documentElement.dataset)
        held.push(send);
      else send();
    };
    Object.assign(window, {
      releaseScheduler: () => {
        released = true;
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

test("タッチ端末のワイプでロゴの大きさを保ち、再生後も耳としっぽを押せる", async ({
  page,
  isMobile,
  browserName,
}) => {
  test.skip(!isMobile || browserName !== "chromium", "WebCodecs 対応のタッチ端末で確認する");
  await page.addInitScript(() => {
    new MutationObserver((_, observer) => {
      const canvas = document.querySelector<HTMLCanvasElement>("#loading-screen [role=img] canvas");
      if (!canvas) return;
      observer.disconnect();
      // 箱だけが正しい大きさで、絵が左上に縮んでいた不具合を拾う。マスクを掛ける前の絵の広がりを測る。
      const sample = document.createElement("canvas");
      sample.width = 100;
      sample.height = 50;
      const ctx = sample.getContext("2d")!;
      ctx.drawImage(canvas, 0, 0, 100, 50);
      const { data } = ctx.getImageData(0, 0, 100, 50);
      const x: number[] = [];
      const y: number[] = [];
      for (let i = 0; i < 5000; i++) {
        if (data[i * 4 + 3] < 128) continue;
        x.push(i % 100);
        y.push(Math.floor(i / 100));
      }
      Object.assign(window, {
        logoBounds: [Math.min(...x), Math.min(...y), Math.max(...x), Math.max(...y)],
      });
    }).observe(document, { childList: true, subtree: true });
  });
  await page.goto("/ja", { waitUntil: "domcontentloaded" });
  await expect(page.locator("#loading-screen")).toBeHidden({ timeout: 20000 });
  const [left, top, right, bottom] = await page.evaluate(
    () => (window as unknown as { logoBounds: number[] }).logoBounds,
  );
  expect(left).toBeLessThan(15);
  expect(top).toBeLessThan(12);
  expect(right).toBeGreaterThan(85);
  expect(bottom).toBeGreaterThan(38);
  const logo = page.locator("[data-page] [data-intro-ready]");
  await expect(logo.locator("canvas")).toHaveCount(0);
  await expect(logo.locator("svg")).toBeVisible();
  for (const part of ["earL", "earR", "tail"]) {
    const changed = await logo.evaluate(async (el, part) => {
      // 前の反応の描き替えが止むまで待ってから押す。止まない動きを、押した反応と取り違えないため
      // 5 秒たっても止まなければ失敗にする
      await new Promise<void>((resolve, reject) => {
        let quiet = setTimeout(() => done(), 300);
        const giveUp = setTimeout(() => done(new Error("ロゴの描き替えが止まない")), 5000);
        const observer = new MutationObserver(() => {
          clearTimeout(quiet);
          quiet = setTimeout(() => done(), 300);
        });
        observer.observe(el, { attributes: true, subtree: true });
        function done(error?: Error) {
          clearTimeout(quiet);
          clearTimeout(giveUp);
          observer.disconnect();
          if (error) reject(error);
          else resolve();
        }
      });
      // 描き替えは Lottie の次の整数フレームで起きる。混んだ CI では 2 回の requestAnimationFrame では届かないことがある
      return new Promise<boolean>((resolve) => {
        const timer = setTimeout(() => {
          observer.disconnect();
          resolve(false);
        }, 2000);
        const observer = new MutationObserver(() => {
          clearTimeout(timer);
          observer.disconnect();
          resolve(true);
        });
        observer.observe(el, { attributes: true, subtree: true });
        el.querySelector(".intro-hit." + part)!.dispatchEvent(
          new MouseEvent("click", { bubbles: true }),
        );
      });
    }, part);
    expect(changed, part).toBe(true);
  }
});

test("連番の読み込みが失敗しても SVG でイントロを終える", async ({
  page,
  isMobile,
  browserName,
}) => {
  test.skip(!isMobile || browserName !== "chromium", "WebCodecs 対応のタッチ端末で確認する");
  let intercepted = false;
  await page.route("**/intro-*.webp", (route) => {
    intercepted = true;
    return route.abort();
  });
  await page.goto("/ja", { waitUntil: "domcontentloaded" });
  await expect(page.locator("[data-page] [data-intro-ready] svg")).toBeVisible({ timeout: 20000 });
  expect(intercepted).toBe(true);
  await expect(page.locator("[data-intro-ready] canvas")).toHaveCount(0);
});
