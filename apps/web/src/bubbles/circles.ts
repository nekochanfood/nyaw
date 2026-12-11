/*
  背景の丸の並び。[中心の x, 中心の y, 半径, 濃さ, 縦長の画面にも出すか] で、座標はフルロゴ
  （assets/logos/Logo_Full_*.svg）の SVG のもの。大きさと濃さの組はロゴの地の円をもとにする。位置は、丸どうしが
  離れていて、回転のどの角度でも大きな空白ができにくい並びを選んで固定した（circles.test.ts が重ならないことを
  確かめる）。丸は多いと不快に見えるので増やさない。縦長の画面は丸が詰まって見えるので、小さい丸を出さない
*/
export const BUBBLES = [
  [141.2, 151.3, 54.14, "strong", true],
  [213, -25, 54.14, "strong", true],
  [304.4, 60.6, 54.14, "strong", true],
  [26.1, 90.6, 54.14, "strong", true],
  [225.1, 109, 28.28, "soft", true],
  [129.6, 31.2, 28.28, "strong", true],
  [274.2, 142.3, 21.84, "strong", false],
  [69.7, 15.5, 21.84, "strong", false],
  [176, 71, 21.12, "soft", false],
  [325.8, 148.2, 21.12, "soft", false],
  [222.5, 184, 21.12, "soft", false],
  [128.8, -34, 20.34, "strong", false],
  [107, 78.9, 15.33, "soft", false],
  [219.3, 56.6, 15.33, "soft", false],
] as const;

/**
 * 縦長の画面だけに足す丸。置いた向きではカードの左右の外にあり（最初に見える構図は変わらない）、層の回転で
 * 入ってくる。縦長の画面は出す丸が少なく、これがないと回った向きによってカードの上下が大きく空く
 */
export const TALL_BUBBLES = [
  [254, 217, 54.14, "strong"],
  [56, -77, 54.14, "strong"],
] as const;

/** ロゴの中心。並びはここをカードの中央に合わせる */
export const CENTER = { x: 176.245, y: 75.095 };

/** 丸の中心の、ロゴの中心からの距離 */
export const fromCenter = ([x, y]: readonly [number, number, ...unknown[]]) =>
  Math.hypot(x - CENTER.x, y - CENTER.y);

/** 丸のイントロで入る順番（BUBBLES と同じ並び）。中央に近い丸が先で、0 から数える */
export const INTRO_ORDER = BUBBLES.map(
  (bubble) => BUBBLES.filter((other) => fromCenter(other) < fromCenter(bubble)).length,
);
