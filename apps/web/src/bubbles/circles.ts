/*
  背景の円配置データ。`[中心 x, 中心 y, 半径, 濃さ, 縦長画面でも表示するか]` のタプルで、座標はフルロゴ
  （`assets/logos/Logo_Full_*.svg`）の SVG 座標系に基づく。サイズと濃さの組み合わせはロゴ背景の円をもとにしている。
  位置は円同士が離れ、どの回転角でも大きな空白が生じにくい配置を選定して固定した（`circles.test.ts` で非重複を検証する）。
  円が多すぎると視覚的に煩雑になるため増やさない。縦長画面では密集して見えるため小さい円は非表示にする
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
 * 縦長画面にのみ追加する円。初期角度ではカード左右の外側に位置し（初期構図は変わらない）、レイヤーの回転によって
 * 画面内へ入ってくる。縦長画面は表示数が少なく、これがないと回転角によってカード上下に大きな空白が生じる
 */
export const TALL_BUBBLES = [
  [254, 217, 54.14, "strong"],
  [56, -77, 54.14, "strong"],
] as const;

/** ロゴの中心座標。配置はこの点をカード中央へ合わせる */
export const CENTER = { x: 176.245, y: 75.095 };

/** 円の中心とロゴ中心との距離 */
export const fromCenter = ([x, y]: readonly [number, number, ...unknown[]]) =>
  Math.hypot(x - CENTER.x, y - CENTER.y);

/** 円のイントロ入場順（`BUBBLES` と同順）。中央に近い円ほど先で、0始まり */
export const INTRO_ORDER = BUBBLES.map(
  (bubble) => BUBBLES.filter((other) => fromCenter(other) < fromCenter(bubble)).length,
);
