/*
  ロゴのイントロで右耳が動き出すときに半分進むように、カードと読み込み画面の
  背景色を、標準からブランドの色へ、中央から円が広がるように塗り替える。進み具合は帯と同じイージングで、ロゴの再生
  フレームから決める。丸（bubbles.css）は、ブランドの色になった円の内側にだけマスクして表示する。styles.css の .brand-wipe と
  .brand-mask は、要素ごとに --wipe（広がった円の大きさ。0〜1。1で要素の四隅まで届く）を読む。
*/

/** 帯の動き。assets/animations/logo-full/build.mjs の SWEEP のフレーム（introLogo.test.ts が検証する） */
export const SWEEP = { from: 64, to: 174, fps: 60 };
export const RIGHT_EAR_FRAME = 120;
export const WIPE_FROM = RIGHT_EAR_FRAME - SWEEP.fps / 2;
// bubbles.css の transform（1.6秒）。画面外から入る分、移動の中間を右耳より0.3秒早める。
export const BUBBLES_FROM = RIGHT_EAR_FRAME - (1.6 / 2 + 0.3) * SWEEP.fps;
export const WIPE_TO = RIGHT_EAR_FRAME + SWEEP.fps / 2;
export const SWEEP_MS = ((SWEEP.to - SWEEP.from) * 1000) / SWEEP.fps;

/** CSS の cubic-bezier(0.85, 0, 0.15, 1)。Lottie の帯のイージング（build.mjs の CIRC_IN_OUT）と同じ */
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
 * 塗り替えを進めるのは読み込み画面の中だけ。下のページのカードと丸は隠れていて、塗り替えを終えると
 * data-brand-in でまとめてブランドの色になる。毎フレーム再描画すると、見えない分の負荷でフレームレートが落ちる
 */
const targets = () =>
  document.querySelectorAll<HTMLElement>("#loading-screen.brand-wipe, #loading-screen .brand-mask");

/** ロゴの再生が `frame` のときの塗り替えを置く。右耳が動くときに半径が半分になる */
export function sweepBrand(frame: number) {
  const root = document.documentElement.dataset;
  // 塗り替えを見せずに、はじめからブランドの色にしているとき（別のページから移ってきたとき）は進めない
  if (frame < BUBBLES_FROM || ("brandIn" in root && !("brandWiping" in root))) return;
  // 先に入る丸が背景を完成色に切り替えないよう、ワイプを予約する。
  root.brandWiping = "";
  if (frame < WIPE_FROM) return;
  if (frame >= WIPE_TO) return finishBrand();
  const e = circInOut((frame - WIPE_FROM) / (WIPE_TO - WIPE_FROM));
  for (const el of targets()) el.style.setProperty("--wipe", String(e));
}

/** 塗り替えを終える（全部ブランドの色。マスクも外す） */
export function finishBrand() {
  clearWipe();
  document.documentElement.dataset.brandIn = "";
}

/** 塗り替えを再実行できるようにリセットする */
export function resetBrand() {
  clearWipe();
  delete document.documentElement.dataset.brandIn;
  delete document.documentElement.dataset.brandWiping;
}

function clearWipe() {
  for (const el of targets()) el.style.removeProperty("--wipe");
}
