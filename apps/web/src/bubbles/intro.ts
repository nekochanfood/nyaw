/*
  丸のイントロの状態。サーバーの HTML にある丸を、ハイドレーションを待たずに <html> の属性で直接動かす
  （bubbles.css）。ロゴの再生中に React の状態を変えると、ハイドレーションが割り込んで再生がカクつくことがある。
  - data-brand-in: あれば、カードの地の色が標準からブランドへ塗り替わり始めている（styles.css の .brand-wipe）
  - data-bubbles-in: あれば、丸はイントロを始めている（始め終えている）。塗り替わりが終わってから始める
  - data-bubbles-ccw: あれば、回転（イントロの回り込みと、常時の回転）は反時計回り。向きは丸を出すたびに
    ランダムに決める
*/

/**
 * 回転の向きを決める（`<head>` に埋め込む）。途中で向きを変えると丸が飛ぶので、最初の描画の前に決める
 */
export const bubbleTurnScript = `document.documentElement.toggleAttribute("data-bubbles-ccw",Math.random()<0.5)`;

/** 丸のイントロを始めたか */
export const bubblesEntered = () => "bubblesIn" in document.documentElement.dataset;

/** カードの地の色の塗り替えの時間（ms）。styles.css の .brand-wipe と同じにする */
export const BRAND_MS = 1600;

let entering: Promise<unknown> | null = null;
/** やり直した回数。待つ間にやり直されたかを見分ける */
let generation = 0;

/**
 * ロゴの斜めの帯が動き出したら呼ぶ。カードの地の色の塗り替えを始め、終わってから丸のイントロを始める。
 * 返す Promise は、全部の丸が入り終えたら解決する（動きを減らす設定のときは、塗り替えも待たない）。
 * 何度呼んでもよく、始めた後に呼ぶと、残りの動きを待つ
 */
export function enterBubbles() {
  entering ??= enter();
  return entering;
}

async function enter() {
  const root = document.documentElement;
  const mine = generation;
  root.dataset.brandIn = "";
  if (root.classList.contains("motion")) await new Promise((done) => setTimeout(done, BRAND_MS));
  // 待つ間にやり直しになっていたら、何もしない
  if (generation !== mine) return;
  root.dataset.bubblesIn = "";
  // 丸に掛かる動きはイントロのトランジションだけ（常時の回転は層に掛ける）
  const moving = [...document.querySelectorAll(".bubble")].flatMap((el) => el.getAnimations());
  await Promise.allSettled(moving.map((animation) => animation.finished));
}

/** 次に丸を出すときに、イントロからやり直す。回転の向きも決め直す */
export function resetBubbles() {
  entering = null;
  generation++;
  delete document.documentElement.dataset.brandIn;
  delete document.documentElement.dataset.bubblesIn;
  document.documentElement.toggleAttribute("data-bubbles-ccw", Math.random() < 0.5);
}
