/*
  丸のイントロの状態と、読み込み画面の丸の指定。サーバーの HTML にある丸を、ハイドレーションを待たずに <html> の
  属性で直接動かす（bubbles.css）。ロゴの再生中に React の状態を変えると、ハイドレーションが割り込んで再生が
  カクつくことがある。
  - data-bubbles-in: あれば、丸はイントロを始めている（始め終えている）
  - data-bubbles-ccw: あれば、回転（イントロの回り込みと、常時の回転）は反時計回り。向きは丸を出すたびに
    ランダムに決める
*/

/**
 * 回転の向きを決める（`<head>` に埋め込む）。途中で向きを変えると丸が飛ぶので、最初の描画の前に決める
 */
export const bubbleTurnScript = `document.documentElement.toggleAttribute("data-bubbles-ccw",Math.random()<0.5)`;

/** 丸のイントロを始めたか */
export const bubblesEntered = () => "bubblesIn" in document.documentElement.dataset;

/**
 * 丸のイントロを始める。返す Promise は、全部の丸が入り終えたら解決する（丸がないときや、動きを減らす設定の
 * ときはすぐ）。何度呼んでもよく、始めた後に呼ぶと、残りの動きを待つ
 */
export function enterBubbles() {
  document.documentElement.dataset.bubblesIn = "";
  // 丸に掛かる動きはイントロのトランジションだけ（常時の回転は層に掛ける）
  const moving = [...document.querySelectorAll(".bubble")].flatMap((el) => el.getAnimations());
  return Promise.allSettled(moving.map((animation) => animation.finished));
}

/**
 * 読み込み画面の丸を端で薄める枠（bubbles.css の --shape-*）を指定する。insets は枠の四辺の内側への長さ（px）、
 * amount は薄める強さ（0〜1）
 */
export function shapeLoadingBubbles(
  screen: Element,
  insets: Record<"top" | "right" | "bottom" | "left", number>,
  amount: number,
) {
  const bubbles = screen.querySelector<HTMLElement>("[data-loading-bubbles]");
  if (!bubbles) return;
  for (const [side, length] of Object.entries(insets)) {
    bubbles.style.setProperty(`--shape-${side}`, `${length}px`);
  }
  bubbles.style.setProperty("--shape-amount", String(amount));
}

/** 次に丸を出すときに、イントロからやり直す。回転の向きも決め直す */
export function resetBubbles() {
  delete document.documentElement.dataset.bubblesIn;
  document.documentElement.toggleAttribute("data-bubbles-ccw", Math.random() < 0.5);
}
