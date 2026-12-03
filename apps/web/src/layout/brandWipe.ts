/*
  ロゴのイントロで斜めの帯（assets/animations/logo-full/build.mjs の SWEEP）が動き出すのと同時に、カードと読み込み画面の
  地の色を、標準からブランドの色へ、中央から丸が広がるように塗り替える。進み具合は帯と同じ時間と緩急で、ロゴの再生
  フレームから決める。丸（bubbles.css）は、ブランドの色になった丸の内側にだけマスクして見せる。styles.css の .brand-wipe と
  .brand-mask は、要素ごとに --wipe（広がった丸の大きさ。0〜1。1 で要素の四隅まで届く）を読む。
*/

/** 帯の動き。assets/animations/logo-full/build.mjs の SWEEP のフレーム（introLogo.test.ts が確かめる） */
export const SWEEP = { from: 64, to: 174 };

/** CSS の cubic-bezier(0.85, 0, 0.15, 1)。Lottie の帯の緩急（build.mjs の CIRC_IN_OUT）と同じ */
function circInOut(t: number) {
  const at = (u: number, a: number, b: number) =>
    3 * (1 - u) ** 2 * u * a + 3 * (1 - u) * u ** 2 * b + u ** 3;
  let [lo, hi] = [0, 1];
  for (let i = 0; i < 24; i++) {
    const mid = (lo + hi) / 2;
    if (at(mid, 0.85, 0.15) < t) lo = mid;
    else hi = mid;
  }
  return at((lo + hi) / 2, 0, 1);
}

const targets = () => document.querySelectorAll<HTMLElement>(".brand-wipe, .brand-mask");

/** ロゴの再生が `frame` のときの塗り替えを置く。帯が動き出す前は何もしない。帯が動き終えたら、塗り替えを終える */
export function sweepBrand(frame: number) {
  const root = document.documentElement.dataset;
  // 塗り替えを見せずに、はじめからブランドの色にしているとき（別のページから移ってきたとき）は進めない
  if (frame < SWEEP.from || ("brandIn" in root && !("brandWiping" in root))) return;
  document.documentElement.dataset.brandWiping = "";
  if (frame >= SWEEP.to) return finishBrand();
  const e = circInOut((frame - SWEEP.from) / (SWEEP.to - SWEEP.from));
  for (const el of targets()) el.style.setProperty("--wipe", String(e));
}

/** 塗り替えを終える（全部ブランドの色。マスクも外す） */
export function finishBrand() {
  for (const el of targets()) el.style.removeProperty("--wipe");
  document.documentElement.dataset.brandIn = "";
}

/** 塗り替えをやり直せるように戻す */
export function resetBrand() {
  for (const el of targets()) el.style.removeProperty("--wipe");
  delete document.documentElement.dataset.brandIn;
  delete document.documentElement.dataset.brandWiping;
}
