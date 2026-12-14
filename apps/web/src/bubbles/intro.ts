import { resetBrand } from "@/layout/brandWipe";

/*
  丸のイントロの状態。サーバーの HTML にある丸を、ハイドレーションを待たずに <html> の属性で直接動かす
  （bubbles.css）。ロゴの再生中に React の状態を変えると、ハイドレーションが割り込んで再生がカクつくことがある。
  - data-brand-in: あれば、地の色の塗り替えを終えている（layout/brandWipe.ts。styles.css の .brand-wipe）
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
 * ときはすぐ）。何度呼んでもよく、始めた後に呼ぶと、残りの動きを待つ。
 * 丸は、地の色の塗り替え（layout/brandWipe.ts）でブランドの色になった側にだけ見える。ロゴが塗り替えを進めていない
 * （ロゴを出さない、動きを減らす設定）ときは、はじめからブランドの色にする
 */
export function enterBubbles() {
  const root = document.documentElement;
  root.dataset.bubblesIn = "";
  if (!("brandWiping" in root.dataset)) root.dataset.brandIn = "";
  return waitForBubbles();
}

/** 丸ごとの出入りだけを待つ。層全体の常時回転は待たない。 */
export function waitForBubbles() {
  const moving = [...document.querySelectorAll(".bubble")].flatMap((el) => el.getAnimations());
  return Promise.allSettled(moving.map((animation) => animation.finished));
}

let kept = false;

/** 次に丸が外れるときは、イントロの状態を残す（About ページのパネルへ丸を引き継ぐとき。about/handoff.ts） */
export const keepBubbles = () => {
  kept = true;
};

/**
 * 丸が外れたときに呼ぶ（外れた後に遅れて呼ばれる）。引き継ぐとき（keepBubbles）のほかは、次に出すときにイントロから
 * やり直す。移った先がもうランディングページ（About ページのパネルから移ったとき）なら、地の色はそのページが決めた
 * （IntroLogo）ので戻さず、丸だけやり直す
 */
export function leaveBubbles() {
  if (kept) kept = false;
  else if (document.querySelector(".brand-wipe")) restartBubbles();
  else resetBubbles();
}

/** 次に丸を出すときに、イントロからやり直す。回転の向きも決め直す */
export function resetBubbles() {
  resetBrand();
  restartBubbles();
}

function restartBubbles() {
  delete document.documentElement.dataset.bubblesIn;
  document.documentElement.toggleAttribute("data-bubbles-ccw", Math.random() < 0.5);
}
