/**
 * 本文のカードの左上の角を、メニューのボタンの形にえぐる。えぐった所は帯の色で塗り、カードの縁がボタンの周りを
 * 空き（GAP）を空けて囲み、両端はなめらかに左辺と上辺へつながる。
 * 形は、ボタンの円（半径 R）を左上の角から (C, C) に置き、左辺と上辺のそれぞれと、円に外から接する半径 FILLET の円弧で
 * つなぐ（C = R * √2。左辺と上辺の中間を通る対角線について対称）。ボタンはこの円の中心に置く（Header）
 */
export const NOTCH_BUTTON = 40;
const GAP = 4;
const FILLET = 16;
const R = NOTCH_BUTTON / 2 + GAP;
/** 円の中心の、カードの角からの距離（px） */
export const NOTCH_CENTER = Math.round(R * Math.SQRT2);

// 左辺に接する円弧の中心 Q = (FILLET, Y)。円の中心 C との距離が R + FILLET になる Y を解く
const Y = NOTCH_CENTER + Math.sqrt((R + FILLET) ** 2 - (NOTCH_CENTER - FILLET) ** 2);
const touch = (x: number, y: number) => {
  const k = R / (R + FILLET);
  return [NOTCH_CENTER + (x - NOTCH_CENTER) * k, NOTCH_CENTER + (y - NOTCH_CENTER) * k];
};
const [x1, y1] = touch(FILLET, Y);
const [x2, y2] = touch(Y, FILLET);
const f = (n: number) => n.toFixed(2);
// 1px はみ出して描き、帯との継ぎ目を出さない
const PATH =
  `M-1 -1 L-1 ${f(Y)} L0 ${f(Y)} A${FILLET} ${FILLET} 0 0 1 ${f(x1)} ${f(y1)} ` +
  `A${R} ${R} 0 0 0 ${f(x2)} ${f(y2)} A${FILLET} ${FILLET} 0 0 1 ${f(Y)} 0 L${f(Y)} -1 Z`;

/** 本文の窓（帯の内側）の左上に置く。親は位置の基準にする */
export function CornerNotch() {
  const size = Math.ceil(Y) + 1;
  return (
    <svg
      aria-hidden
      width={size}
      height={size}
      viewBox={`0 0 ${size} ${size}`}
      className="absolute top-0 left-0 overflow-visible fill-frame"
    >
      <path d={PATH} />
    </svg>
  );
}
