/*
  背景の丸の並び。フルロゴ（assets/logos/Logo_Full_*.svg）の地の円をもとにする。[中心の x, 中心の y, 半径, 濃さ] は
  SVG の座標で、ロゴの 12 個は半径がロゴのまま。ロゴでは一部の丸が重なっているので、離れるところまで位置だけを
  ずらしてある（circles.test.ts が確かめる）。ロゴでしっぽがある右上は丸がなく、背景では空いて見えるので、最後の
  2 個を足した。丸は多いと不快に見えるので、これ以上は増やさない
*/
export const BUBBLES = [
  [62.14, 141.12, 54.14, "strong"],
  [226, 178.5, 54.14, "strong"],
  [172.5, -22.8, 54.14, "strong"],
  [340.4, 145.6, 54.14, "strong"],
  [223.6, 44.8, 20.34, "strong"],
  [51.5, 54.1, 21.84, "strong"],
  [146.3, 97.2, 21.84, "strong"],
  [110.5, 51.3, 28.28, "soft"],
  [238.4, 92.8, 21.12, "soft"],
  [147.4, 146.1, 21.12, "soft"],
  [197.3, 106.2, 15.33, "soft"],
  [178.4, 52.9, 15.33, "soft"],
  [284, 50, 28.28, "strong"],
  [272, -10, 21.12, "soft"],
] as const;

/** ロゴの中心。並びはここをカードの中央に合わせる */
export const CENTER = { x: 176.245, y: 75.095 };

/** 丸の中心の、ロゴの中心からの距離 */
export const fromCenter = ([x, y]: (typeof BUBBLES)[number]) =>
  Math.hypot(x - CENTER.x, y - CENTER.y);

/** 丸のイントロで入る順番（BUBBLES と同じ並び）。中央に近い丸が先で、0 から数える */
export const INTRO_ORDER = BUBBLES.map(
  (bubble) => BUBBLES.filter((other) => fromCenter(other) < fromCenter(bubble)).length,
);
