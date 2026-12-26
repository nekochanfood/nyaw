import type { NotchCorner } from "@/layout/CornerNotch";

/**
 * 読み込み画面が消えた直後の、角のボタンの登場の順番。左上から時計回りに出す。左下にボタンを置くときは、最後に足す
 */
const ORDER: NotchCorner[] = ["top-left", "top-right", "bottom-right"];
/** 最初の角が動き出すまでの待ちと、次の角が動き出すまでの間（ms）。前のボタンがほぼ定位置に着いてから、次が動き出す */
const START_MS = 300;
const STEP_MS = 450;
/** 同じ角の並びの2つ目は、次の角より先に出す */
export const ROW_MS = 300;

let start: number | undefined;

/**
 * 角のボタンが動き出すまでの待ち（ms）。読み込み画面が消えてから呼ぶ。最初に呼ばれた時刻から数え、登場の時間を過ぎたら0
 * （あとからスクロールやページの遷移で出るボタンは待たせない）
 */
export function introDelay(corner: NotchCorner, now = performance.now()) {
  start ??= now;
  return Math.max(0, start + START_MS + ORDER.indexOf(corner) * STEP_MS - now);
}
