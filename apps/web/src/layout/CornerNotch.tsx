/**
 * 本文のカードの左上の角を、メニューのボタンの形にえぐる。えぐった所は帯の色で塗り、カードの縁がボタンの周りを
 * 空き（GAP）を空けて囲み、両端はなめらかに左辺と上辺へつながる。
 * 形は、ボタンの円（半径 R）を左辺と上辺に接する (R, R) に置き、左辺と上辺のそれぞれと、円に外から接する半径 FILLET の円弧で
 * つなぐ（左辺と上辺の中間を通る対角線について対称）。ボタンはこの円の中心に置く（Header）。
 * ボタンの大きさは ui/variants の iconXl（md 未満は 48px、md 以上は 56px）で、styles.css の --notch-button が持つ。
 * 形はこの大きさごとに描き、md の幅で切り替える
 */
/** ボタンの大きさ（px）。styles.css の --notch-button と合わせる */
const SMALL = 48;
const LARGE = 56;
const GAP = 8;
const FILLET = 12;
const OVERDRAW = 40;
const f = (n: number) => n.toFixed(2);

function shape(button: number) {
  const r = button / 2 + GAP;
  // 左辺に接する円弧の中心 Q = (FILLET, y)。円の中心 (r, r) との距離が r + FILLET になる y を解く
  const y = r + Math.sqrt((r + FILLET) ** 2 - (r - FILLET) ** 2);
  const touch = (x: number, y: number) => {
    const k = r / (r + FILLET);
    return [r + (x - r) * k, r + (y - r) * k];
  };
  const [x1, y1] = touch(FILLET, y);
  const [x2, y2] = touch(y, FILLET);
  // 左と上の外側へ OVERDRAW だけはみ出して描く。登場で行き過ぎて右下へずれても、角に隙間が出ない（外側は黒い外枠）
  const path =
    `M${-OVERDRAW} ${-OVERDRAW} L${-OVERDRAW} ${f(y)} L0 ${f(y)} A${FILLET} ${FILLET} 0 0 1 ${f(x1)} ${f(y1)} ` +
    `A${r} ${r} 0 0 0 ${f(x2)} ${f(y2)} A${FILLET} ${FILLET} 0 0 1 ${f(y)} 0 L${f(y)} ${-OVERDRAW} Z`;
  return { path, size: Math.ceil(y) + 1, r };
}

function Notch({ button, className }: { button: number; className: string }) {
  const { path, size, r } = shape(button);
  return (
    <svg
      aria-hidden
      width={size}
      height={size}
      viewBox={`0 0 ${size} ${size}`}
      data-notch
      // ボタンの中心（円の中心）を軸に、ボタンと一体で動く（Header）
      style={{ transformOrigin: `${r}px ${r}px` }}
      className={`absolute top-0 left-0 overflow-visible fill-outer ${className}`}
    >
      <path d={path} />
    </svg>
  );
}

/** 本文の窓（帯の内側）の左上に置く。親は位置の基準にする */
export function CornerNotch() {
  return (
    <>
      <Notch button={SMALL} className="md:hidden" />
      <Notch button={LARGE} className="max-md:hidden" />
    </>
  );
}
