import { expect, type Page } from "@playwright/test";

/** ページの例外とコンソールのエラーを集め、呼び出したときに何もなかったことを確かめる */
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
 * Adobe Fonts の書体が当たるまで待つ。当たると文字の幅が変わって並びがずれるので、押してから離すまでの間にずれると、
 * 押した所と離した所が別の要素になってクリックが届かない（メニューは開いた直後に閉じる）。スクリプトを読み込めなければ
 * すぐ `wf-inactive` が付く（src/fonts.ts）。読み込みが終わらないときは 10 秒で待つのをやめ、それからは待たない
 * （ページを開くたびに待つと、何度も開くテストが期限を超える）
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
 * 画面の中の移動で、移る先のページのコードを読み込み終え、表示するまで待つ（path は言語を除いたパス）。URL と
 * ヘッダーの点は読み込みの前に変わる。読み込みの途中で次の `page.goto` を呼ぶと、Firefox がモジュールの読み込みを
 * 中断し、ルーターがそれを配布の更新とみなして元のページを読み込み直すので、`goto` が NS_BINDING_ABORTED で失敗する。
 */
export async function waitForShown(page: Page, path: string) {
  await expect(page.locator("[data-page]")).toHaveAttribute("data-page", path);
}
