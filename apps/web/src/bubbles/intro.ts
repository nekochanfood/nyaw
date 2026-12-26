import { resetBrand } from "@/layout/brandWipe";

/*
  円のイントロ状態管理。サーバーレンダリング済み HTML の円を、ハイドレーション完了を待たずに `<html>` 属性で
  直接制御する（`bubbles.css`）。ロゴ再生中に React 状態を更新するとハイドレーションが割り込んで再生がカクつくことがある。
  - `data-brand-in`: 存在する場合、背景色のワイプが完了済み（`layout/brandWipe.ts`、`styles.css` の `.brand-wipe`）
  - `data-bubbles-in`: 存在する場合、円のイントロが開始済み（または完了済み）
  - `data-bubbles-ccw`: 存在する場合、回転（イントロ回転および常時回転）は反時計回り。方向は表示のたびにランダム決定する
*/

/**
 * 回転方向を初期化する（`<head>` に埋め込む）。途中で方向を変えると円の位置が飛ぶため、初回描画前に決定する
 */
export const bubbleTurnScript = `document.documentElement.toggleAttribute("data-bubbles-ccw",Math.random()<0.5)`;

/** 円のイントロが開始済みかどうかを返す */
export const bubblesEntered = () => "bubblesIn" in document.documentElement.dataset;

/**
 * 円のイントロを開始する。返却する Promise はすべての円が入場完了すると解決する（円が存在しない場合や
 * アニメーション軽減設定時は即座に解決）。複数回呼び出し可能で、開始後に呼ぶと残りのアニメーション完了を待機する。
 * 円は背景色のワイプ（`layout/brandWipe.ts`）でブランド色になった領域にのみ表示される。ロゴがワイプを行わない
 * （ロゴ非表示やアニメーション軽減設定）場合は初期状態からブランド色にする
 */
export function enterBubbles() {
  const root = document.documentElement;
  root.dataset.bubblesIn = "";
  if (!("brandWiping" in root.dataset)) root.dataset.brandIn = "";
  return waitForBubbles();
}

/** 個別の円のトランジション完了のみを待機する。レイヤー全体の常時回転は待たない */
export function waitForBubbles() {
  const moving = [...document.querySelectorAll(".bubble")].flatMap((el) => el.getAnimations());
  return Promise.allSettled(moving.map((animation) => animation.finished));
}

let kept = false;

/** 次回アンマウント時にイントロ状態を維持する（About ページのパネルへ円を引き継ぐ際、`about/handoff.ts`） */
export const keepBubbles = () => {
  kept = true;
};

/**
 * 円のアンマウント時に呼ぶ（遅延実行される）。引き継ぎ指定（`keepBubbles`）がない限り、次回表示時にイントロから
 * 再開するようリセットする。遷移先がすでにランディングページ（About ページのパネルから戻った場合）であれば、
 * 背景色は遷移先ページが決定済み（`IntroLogo`）のため戻さず、円のイントロ状態のみリセットする
 */
export function leaveBubbles() {
  if (kept) kept = false;
  else if (document.querySelector(".brand-wipe")) restartBubbles();
  else resetBubbles();
}

/** 次回表示時にイントロから再開するようリセットする。回転方向も再抽選する */
export function resetBubbles() {
  resetBrand();
  restartBubbles();
}

function restartBubbles() {
  delete document.documentElement.dataset.bubblesIn;
  document.documentElement.toggleAttribute("data-bubbles-ccw", Math.random() < 0.5);
}
