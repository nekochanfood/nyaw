/*
  ロゴのイントロで右耳がぴくっと動き出すのと同時に、カードと読み込み画面の
  地の色を、標準からブランドの色へ、中央から丸が広がるように塗り替える。進み具合は帯と同じ緩急で、ロゴの再生
  フレームから決める。丸（bubbles.css）は、ブランドの色になった丸の内側にだけマスクして見せる。styles.css の .brand-wipe と
  .brand-mask は、要素ごとに --wipe（広がった丸の大きさ。0〜1。1 で要素の四隅まで届く）を読む。
*/

/** 帯の動き。assets/animations/logo-full/build.mjs の SWEEP のフレーム（introLogo.test.ts が確かめる） */
export const SWEEP = { from: 64, to: 174, fps: 60 };
export const WIPE_FROM = 120;
export const SWEEP_MS = ((SWEEP.to - SWEEP.from) * 1000) / SWEEP.fps;

/** CSS の cubic-bezier(0.85, 0, 0.15, 1)。Lottie の帯の緩急（build.mjs の CIRC_IN_OUT）と同じ */
export function circInOut(t: number) {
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

/**
 * 塗り替えを進めるのは、読み込み画面の中だけ。下のページのカードと丸は隠れていて、塗り替えを終えると
 * data-brand-in でまとめてブランドの色になる。毎フレーム描き直すと、見えない分の負荷でフレームレートが落ちる
 */
const targets = () =>
  document.querySelectorAll<HTMLElement>("#loading-screen.brand-wipe, #loading-screen .brand-mask");

/** ロゴの再生が `frame` のときの塗り替えを置く。帯が動き終えたら、塗り替えを終える */
export function sweepBrand(frame: number) {
  const root = document.documentElement.dataset;
  // 塗り替えを見せずに、はじめからブランドの色にしているとき（別のページから移ってきたとき）は進めない
  if (frame < SWEEP.from || ("brandIn" in root && !("brandWiping" in root))) return;
  // 丸が先に動き始めるとき、enterBubbles が背景を完成色に切り替えないようにする。
  root.brandWiping = "";
  if (frame < WIPE_FROM) return;
  if (frame >= SWEEP.to) return finishBrand();
  const e = circInOut((frame - WIPE_FROM) / (SWEEP.to - WIPE_FROM));
  for (const el of targets()) el.style.setProperty("--wipe", String(e));
}

/** 塗り替えを終える（全部ブランドの色。マスクも外す） */
export function finishBrand() {
  clearWipe();
  document.documentElement.dataset.brandIn = "";
}

/** 塗り替えをやり直せるように戻す */
export function resetBrand() {
  clearWipe();
  delete document.documentElement.dataset.brandIn;
  delete document.documentElement.dataset.brandWiping;
}

function clearWipe() {
  for (const el of targets()) el.style.removeProperty("--wipe");
}
