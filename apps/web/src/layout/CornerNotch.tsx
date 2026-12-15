/**
 * 本文のカードの左上の角を、メニューのボタンの形にえぐる。えぐった所は黒い外枠の色で塗り、カードの縁がボタンの周りを
 * 空き（GAP）を空けて囲み、両端はなめらかに左辺と上辺へつながる。
 * 形は、ボタンの円（半径 R = ボタンの半径 + GAP）を左辺と上辺に接する (R, R) に置き、左辺と上辺のそれぞれと、円に外から接する
 * 半径 FILLET の円弧でつなぐ（左辺と上辺の中間を通る対角線について対称）。ボタンはこの円の中心に置く（Header）。
 * ボタンの大きさは ui/variants の iconXl（md 未満は 48px、md 以上は 56px）で、styles.css の --notch-button が持つ。
 * 形はこの大きさごとに描き、md の幅で切り替える。
 * 登場の動き（Header）では、形そのものは動かさず、ボタンの今の位置と大きさから `notchPath` で曲線を毎フレーム計算し直す
 */
/** ボタンの大きさ（px）。styles.css の --notch-button と合わせる */
export const NOTCH_SMALL = 48;
export const NOTCH_LARGE = 56;
export const NOTCH_GAP = 8;
export const NOTCH_FILLET = 12;
const OVERDRAW = 40;
const f = (n: number) => n.toFixed(2);

/**
 * 円（中心が左辺と上辺から対角線上に `center` の所、半径 `radius`）を囲む凹みの曲線。`fillet` は左辺と上辺へつなぐ円弧の半径。
 * 円が角から離れているとき（center が 0 に近い、または負）は、つなぐ円弧が作れないので、円が左辺と上辺を切る形になる。
 * `fillet` に 0 を渡すとその形になるので、呼び出し側は center に合わせて fillet を 0 から増やせば、形が途切れずに変わる。
 * 円が窓に届いていないときは空の文字列
 */
export function notchPath(center: number, radius: number, fillet: number) {
  const k = radius + fillet;
  const gap = center - fillet;
  if (radius <= 0 || k * k <= gap * gap) return "";
  // 左辺に接する円弧の中心 Q = (fillet, y)。円の中心との距離が radius + fillet になる y を解く
  const y = center + Math.sqrt(k * k - gap * gap);
  // 円と円弧の接点（左辺側）と、対角線について対称な上辺側
  const x1 = center + ((fillet - center) * radius) / k;
  const y1 = center + ((y - center) * radius) / k;
  // 接点が入れ替わるほど円が角に近いときは、つなぐ円弧を使わない
  if (x1 >= y1) return notchPath(center, radius, 0);
  // 左と上の外側へ OVERDRAW だけはみ出して描く。外側は黒い外枠なので、はみ出しても見えず、窓の縁に隙間を出さない
  return (
    `M${-OVERDRAW} ${-OVERDRAW} L${-OVERDRAW} ${f(y)} L0 ${f(y)} A${f(fillet)} ${f(fillet)} 0 0 1 ${f(x1)} ${f(y1)} ` +
    `A${f(radius)} ${f(radius)} 0 0 0 ${f(y1)} ${f(x1)} A${f(fillet)} ${f(fillet)} 0 0 1 ${f(y)} 0 L${f(y)} ${-OVERDRAW} Z`
  );
}

function Notch({ button, className }: { button: number; className: string }) {
  const r = button / 2 + NOTCH_GAP;
  const path = notchPath(r, r, NOTCH_FILLET);
  const size = 100;
  return (
    <svg
      aria-hidden
      width={size}
      height={size}
      viewBox={`0 0 ${size} ${size}`}
      data-notch
      data-button={button}
      className={`absolute top-0 left-0 overflow-visible fill-outer ${className}`}
    >
      <path d={path} data-final={path} />
    </svg>
  );
}

/** 本文の窓（帯の内側）の左上に置く。親は位置の基準にする */
export function CornerNotch() {
  return (
    <>
      <Notch button={NOTCH_SMALL} className="md:hidden" />
      <Notch button={NOTCH_LARGE} className="max-md:hidden" />
    </>
  );
}
