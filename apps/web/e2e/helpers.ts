import { expect, type Page } from "@playwright/test";

/** ページの例外とコンソールエラーを収集し、呼び出し時にエラーがないことを検証する */
export function watchErrors(page: Page) {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (m) => {
    if (m.type() === "error") errors.push(m.text());
  });
  return () => expect(errors).toEqual([]);
}

/**
 * 動きを減らす設定でページを開き、操作を受け付けられるようになるまで待つ。
 * 起動の動きやスクロールで現れる要素の動きを待たずに読め、ハイドレーションの前に押して空振りすることもない。
 */
export async function gotoStill(page: Page, path: string) {
  await page.emulateMedia({ reducedMotion: "reduce" });
  // 外部のフォントが応答しなくても、操作可能になるまで待つ
  await page.goto(path, { waitUntil: "domcontentloaded" });
  await page.locator("html[data-hydrated]").waitFor({ state: "attached" });
  await waitForFonts(page);
}

/** キットのスクリプトが応答しなかった。同じワーカーの後のテストでは待たない */
let fontsUnanswered = false;

/**
 * Adobe Fonts のフォントが適用されるまで待つ。適用時に文字幅が変わってレイアウトがずれるため、押下から解放までの間にずれると、
 * 押した位置と離した位置が別の要素になってクリックが成立しない（メニューは開いた直後に閉じる）。スクリプトを読み込めなければ
 * すぐ `wf-inactive` が付く（`src/fonts.ts`）。読み込みが終わらないときは10秒で待機を打ち切り、それ以降は待たない
 * （ページを開くたびに待つと、何度も開くテストがタイムアウトする）
 */
export async function waitForFonts(page: Page) {
  if (fontsUnanswered) return;
  await page
    .waitForFunction(
      () => {
        const html = document.documentElement.classList;
        return (
          !document.querySelector('script[src*="use.typekit.net"]') ||
          html.contains("wf-active") ||
          html.contains("wf-inactive")
        );
      },
      undefined,
      { timeout: 10_000 },
    )
    .catch(() => {
      fontsUnanswered = true;
    });
}

/**
 * ページ内遷移で、遷移先ページのコードを読み込み終えて表示するまで待つ（`path` は言語を除いたパス）。URL と
 * ヘッダーのドットは読み込み前に変わる。読み込み途中で次の `page.goto` を呼ぶと、Firefox がモジュールの読み込みを
 * 中断し、ルーターがそれを配布更新とみなして元のページを再読み込みするため、`goto` が `NS_BINDING_ABORTED` で失敗する。
 */
export async function waitForShown(page: Page, path: string) {
  await expect(page.locator("[data-page]")).toHaveAttribute("data-page", path);
}

/**
 * 以後の描画時刻を、実際の経過時間にかかわらず一定の刻みで進める。実時刻で動かすと、遅い実行環境では
 * フレームが飛び、途中の状態や再生時間が現れない。ページ内で実行する（`fixFrameTime`、`page.addInitScript`）
 */
export function stepFrames(stepMs: number) {
  const frame = window.requestAnimationFrame.bind(window);
  let time = performance.now();
  const epoch = Date.now() - time;
  let last = 0;
  window.requestAnimationFrame = (callback) =>
    frame((real) => {
      // 同じ描画で呼ぶ関数には、同じ時刻を渡す
      if (real !== last) time += stepMs;
      last = real;
      callback(time);
    });
  performance.now = () => time;
  // anime.js は、読み込んだ時の `Date.now` で時刻を計測する
  Date.now = () => Math.round(epoch + time);
}

/**
 * 動きのあるページを開き、ヘッダーを操作できるようになったら時間を止める。以後は `page.clock.runFor(ms)` で進めた分だけ、
 * 描画のコールバックとタイマーが時刻の順に動く。描画の遅い環境（CI のヘッドレスの WebKit）では、実時間で待つと、途中の
 * 描画が飛んだり、閉じるアニメーションが描かれる前に、クリーンアップのタイマーが要素を外したりする。
 * anime.js は読み込んだ時の `Date.now` を使い続けるため、時計はページを開く前に差し替える（`fixFrameTime` では間に合わない）
 */
export async function gotoStopped(page: Page, path: string) {
  await page.clock.install();
  await page.goto(path, { waitUntil: "domcontentloaded" });
  await page.locator("html[data-header-ready]").waitFor({ state: "attached" });
  // 止める時刻には、止めるまでに過ぎる分より先の時刻しか指定できない
  await page.clock.pauseAt((await page.evaluate(() => Date.now())) + 5000);
}

/** 開いているページで、以後の描画の時刻を一定の刻みで進める */
export const fixFrameTime = (page: Page, stepMs = 16) => page.evaluate(stepFrames, stepMs);
