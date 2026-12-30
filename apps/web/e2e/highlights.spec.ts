import { expect, type Page, test } from "@playwright/test";

/*
  About ページの特徴カルーセル（`src/about/Highlights.tsx`）。アニメーションありでの切り替え時に、ページが横にはみ出したり、
  非表示だった説明が一瞬表示されたりしないことを確認する。Android の Chrome は、はみ出した分だけ画面を横スクロール可能にし、
  横スクロールバーを一瞬出す（モバイルエミュレーションでは、ページ幅の拡大として現れる）
*/

const section = (page: Page) => page.locator("section[aria-labelledby=highlights]");
/** 前後のボタン。見出しの横と画像一覧の端に1つずつあり、端末に合う方だけが表示される */
const caret = (page: Page, name: string) =>
  section(page).getByRole("button", { name, exact: true }).filter({ visible: true });
/**
 * 表示中の説明（アイコン、見出し、本文のセット）。切り替え中は、退場する要素と入場する要素が重なる。非選択の説明も
 * 非表示で配置してあるため、見えている要素だけをカウントする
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
  // フレームごとに、ページの横のはみ出し（スクロール可能な幅と可視幅の差）と画面幅の最大値を記録する。デスクトップでは、
  // 画面幅いっぱいの要素が縦スクロールバーの分だけはみ出す（`body` がクリッピングする）ので、操作前の値と比較する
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
          // 画像の列は外側のコンテナがクリッピングするため除外する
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
  // 2つ目の説明（デスクトップ）が、フレームごとにどれだけ不透明に表示されたかを記録する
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
  }, "VR でデスクトップを操作");
  // 2つ目の説明が入場する前（前の説明が退場している間）に、続けて3つ目へ進む
  const next = caret(page, "次の特徴");
  await next.evaluate((button: HTMLButtonElement) => {
    button.click();
    setTimeout(() => button.click(), 30);
  });
  await expect(section(page).locator("[aria-live] > div:not([aria-hidden]) h3")).toHaveText(
    "手首で時刻を確認",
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
    "手首で時刻を確認",
  );
  await settled(page);
  await expect(desktop).not.toHaveAttribute("data-played", "true");
  await caret(page, "前の特徴").click();
  await expect(desktop).toHaveAttribute("data-played", "true");
});

test("スライドの移動は、コンポジターで再生しても Embla の計算と同じ位置を通る", async ({
  page,
}) => {
  await openCarousel(page);
  // Embla が書く位置（インラインの transform）と、上から再生している位置を、Embla が書いた直後に比べる。Linux の WebKit は、
  // 再生中の要素の計算後の transform を、フレームの時刻ではなく読んだ瞬間の時刻で返す。そのため、フレームの時刻で止めた写しから読む
  await page.evaluate(() => {
    const list = document.querySelector<HTMLElement>(".highlights-fade ul")!;
    const x = (transform: string) => new DOMMatrix(transform || "none").m41;
    const sample = { frames: 0, gap: 0 };
    Object.assign(window, { glideSample: sample });
    const copy = document.body.appendChild(document.createElement("div"));
    new MutationObserver(() => {
      const [playing] = list.getAnimations();
      if (!playing) return;
      sample.frames++;
      const effect = new KeyframeEffect(playing.effect as KeyframeEffect);
      effect.target = copy;
      const still = new Animation(effect);
      still.currentTime = playing.currentTime;
      const gap = Math.abs(x(getComputedStyle(copy).transform) - x(list.style.transform));
      still.cancel();
      sample.gap = Math.max(sample.gap, gap);
    }).observe(list, { attributeFilter: ["style"] });
  });
  // 移動の途中で行き先を変えても、位置は飛ばない
  await caret(page, "次の特徴").evaluate((button: HTMLButtonElement) => {
    button.click();
    setTimeout(() => button.click(), 120);
  });
  await expect(section(page).locator("[aria-live] > div:not([aria-hidden]) h3")).toHaveText(
    "手首で時刻を確認",
  );
  await settled(page);
  await expect
    .poll(() => page.locator(".highlights-fade ul").evaluate((el) => el.getAnimations().length))
    .toBe(0);
  const sample = await page.evaluate(
    () => (window as unknown as { glideSample: { frames: number; gap: number } }).glideSample,
  );
  expect(sample.frames).toBeGreaterThan(0);
  expect(sample.gap).toBeLessThan(1);
});
