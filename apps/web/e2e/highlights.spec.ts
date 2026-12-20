import { expect, type Page, test } from "@playwright/test";

/*
  About ページの特徴のカルーセル（src/about/Highlights.tsx）。動きがあるときの入れ替えで、ページが横にはみ出したり、
  見えていなかった説明が一瞬出たりしないことを確かめる。Android の Chrome は、はみ出した分だけ画面を横に動かせるようにし、
  横のスクロールバーを一瞬出す（モバイルのエミュレーションでは、ページの幅の広がりとして現れる）
*/

const section = (page: Page) => page.locator("section[aria-labelledby=highlights]");
/** 前後のボタン。見出しの横と絵の並びの端に 1 つずつあり、端末に合う方だけが見える */
const caret = (page: Page, name: string) =>
  section(page).getByRole("button", { name, exact: true }).filter({ visible: true });
/**
 * 見えている説明（アイコン、題名、文章の組）。入れ替えの間は、抜けていくものと入ってくるものが重なる。選んでいない説明も
 * 隠して置いてあるので、見えているものだけを数える
 */
const descriptions = (page: Page) =>
  section(page).locator("[aria-live] > div").filter({ visible: true });

/** 動きのある設定で About ページを開き、カルーセルを画面に入れる */
async function openCarousel(page: Page) {
  await page.goto("/ja/about", { waitUntil: "domcontentloaded" });
  await page.locator("html[data-header-ready]").waitFor({ state: "attached" });
  await expect(page.locator("#loading-screen")).toBeHidden();
  await section(page).scrollIntoViewIfNeeded();
  await expect(descriptions(page)).toHaveCount(1);
}

/** 入れ替えが終わり、選んだ説明だけが残って見えるまで待つ */
async function settled(page: Page) {
  await expect(descriptions(page)).toHaveCount(1);
  await expect(descriptions(page)).toHaveCSS("opacity", "1");
}

test("特徴のカルーセルを動かしている間も、ページは横にはみ出さない", async ({ page }) => {
  await openCarousel(page);
  // フレームごとに、ページの横のはみ出し（スクロールできる幅と見える幅の差）と画面の幅の最大値を記録する。デスクトップでは、
  // 画面の幅いっぱいの要素が縦のスクロールバーの分だけはみ出す（body が切る）ので、動かす前の値と比べる
  await page.evaluate(() => {
    const root = document.scrollingElement!;
    const over = () => root.scrollWidth - root.clientWidth;
    const sample = { base: over(), over: over(), width: innerWidth, offenders: [] as string[] };
    Object.assign(window, { overflowSample: sample });
    const tick = () => {
      const now = over();
      if (now > sample.over) {
        sample.over = now;
        // 失敗したときに、どの要素がはみ出したかを示す
        sample.offenders = [...document.querySelectorAll("section[aria-labelledby=highlights] *")]
          // 絵の並びは、その外側の箱が切るので除く
          .filter(
            (el) =>
              !el.closest(".highlights-fade") &&
              el.getBoundingClientRect().right > root.clientWidth + 0.5,
          )
          .slice(0, 5)
          .map((el) => `${el.tagName.toLowerCase()}.${el.className}`.slice(0, 80));
      }
      sample.width = Math.max(sample.width, innerWidth);
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
  const width = await page.evaluate(() => innerWidth);
  // 次へ進むと入ってくる説明が、前へ戻ると抜けていく説明が、右から動く
  for (const name of ["次の特徴", "次の特徴", "前の特徴"]) {
    await caret(page, name).click();
    await settled(page);
  }
  const sample = await page.evaluate(
    () =>
      (window as unknown as { overflowSample: { base: number; over: number; width: number } })
        .overflowSample,
  );
  expect(sample.over, JSON.stringify(sample)).toBeLessThanOrEqual(sample.base);
  expect(sample.width).toBe(width);
});

test("スライドは本文のカードの外に出ない", async ({ page }) => {
  await openCarousel(page);
  // 画面の幅が 3:2 の幅より広いと、カードの左右に外枠が出る。次のスライドは外枠の手前で切れる
  await page.setViewportSize({ width: 1600, height: 600 });
  const card = (await page.locator("[data-card]").boundingBox())!;
  const clip = (await section(page).locator(".highlights-fade").boundingBox())!;
  expect(clip.x).toBeGreaterThanOrEqual(card.x - 0.5);
  expect(clip.x + clip.width).toBeLessThanOrEqual(card.x + card.width + 0.5);
});

test("説明を続けて入れ替えても、まだ見えていない説明は出てこない", async ({ page }) => {
  await openCarousel(page);
  // 2 つ目の説明（デスクトップ）が、フレームごとにどれだけ濃く見えたかを記録する
  await page.evaluate((title) => {
    const max = { opacity: 0 };
    Object.assign(window, { secondMax: max });
    const tick = () => {
      for (const h of document.querySelectorAll(
        "section[aria-labelledby=highlights] [aria-live] h3",
      )) {
        if (h.textContent !== title) continue;
        const style = getComputedStyle(h.parentElement!);
        const opacity = style.visibility === "hidden" ? 0 : Number(style.opacity);
        max.opacity = Math.max(max.opacity, opacity);
      }
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  }, "your desktop, in VR");
  // 2 つ目の説明が入ってくる前（前の説明が抜けている間）に、続けて 3 つ目へ進む
  const next = caret(page, "次の特徴");
  await next.evaluate((button: HTMLButtonElement) => {
    button.click();
    setTimeout(() => button.click(), 30);
  });
  await expect(section(page).locator("[aria-live] > div:not([aria-hidden]) h3")).toHaveText(
    "time on your wrist",
  );
  await settled(page);
  const max = await page.evaluate(
    () => (window as unknown as { secondMax: { opacity: number } }).secondMax.opacity,
  );
  expect(max).toBeLessThan(0.5);
});

test("移動中に通り過ぎた動画は再生せず、止まったスライドの動画だけを再生する", async ({ page }) => {
  await openCarousel(page);
  const desktop = section(page).locator('video[src*="desktop-light"]');
  await desktop.evaluate((video: HTMLVideoElement) => {
    video.play = async () => {
      video.dataset.played = "true";
    };
  });
  await caret(page, "次の特徴").evaluate((button: HTMLButtonElement) => {
    button.click();
    setTimeout(() => button.click(), 30);
  });
  await expect(section(page).locator("[aria-live] > div:not([aria-hidden]) h3")).toHaveText(
    "time on your wrist",
  );
  await settled(page);
  await expect(desktop).not.toHaveAttribute("data-played", "true");
  await caret(page, "前の特徴").click();
  await expect(desktop).toHaveAttribute("data-played", "true");
});
