/*
  円のイントロ状態管理。サーバーレンダリング済み HTML の円を、ハイドレーション完了を待たずに `<html>` 属性で
  直接制御する（`bubbles.css`）。ロゴ再生中に React 状態を更新するとハイドレーションが割り込んで再生がカクつくことがある。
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
 */
export function enterBubbles() {
  document.documentElement.dataset.bubblesIn = "";
  return waitForBubbles();
}

/** 個別の円のトランジション完了のみを待機する。レイヤー全体の常時回転は待たない */
function waitForBubbles() {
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
 * 再開するようリセットする。回転方向も再抽選する
 */
export function leaveBubbles() {
  if (kept) {
    kept = false;
    return;
  }
  delete document.documentElement.dataset.bubblesIn;
  document.documentElement.toggleAttribute("data-bubbles-ccw", Math.random() < 0.5);
}
