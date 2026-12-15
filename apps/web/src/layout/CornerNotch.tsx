/**
 * 本文のカードの左上の角（右下の角は、ページの先頭へ戻るボタン。ScrollTop）を、ボタンの形にえぐる。えぐった所は黒い外枠の色で塗り、カードの縁がボタンの周りを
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
export function notchPath(center: number, radius: number, fillet: number): string {
  const k = radius + fillet;
  const gap = center - fillet;
  if (radius <= 0 || k * k <= gap * gap) return "";
  // 左辺に接する円弧の中心 Q = (fillet, y)。円の中心との距離が radius + fillet になる y を解く
  const y = center + Math.sqrt(k * k - gap * gap);
  // 円と円弧の接点（左辺側）と、対角線について対称な上辺側
  const x1 = center + ((fillet - center) * radius) / k;
  const y1 = center + ((y - center) * radius) / k;
  // 接点が入れ替わるほど円が角に近いときは、つなぐ円弧を使わない（円が左辺と上辺を切る形も作れないときは、何も描かない）
  if (x1 >= y1) return fillet > 0 ? notchPath(center, radius, 0) : "";
  // 左と上の外側へ OVERDRAW だけはみ出して描く。外側は黒い外枠なので、はみ出しても見えず、窓の縁に隙間を出さない
  return (
    `M${-OVERDRAW} ${-OVERDRAW} L${-OVERDRAW} ${f(y)} L0 ${f(y)} A${f(fillet)} ${f(fillet)} 0 0 1 ${f(x1)} ${f(y1)} ` +
    `A${f(radius)} ${f(radius)} 0 0 0 ${f(y1)} ${f(x1)} A${f(fillet)} ${f(fillet)} 0 0 1 ${f(y)} 0 L${f(y)} ${-OVERDRAW} Z`
  );
}

/**
 * 幅 w、高さ h の角丸の四角を囲む凹みの曲線。メニューが開いて広がったときの形。
 * 四角は、窓の角から左上へ `shift` だけずれた所に置く（`shift` が 0 なら、左辺と上辺に接する）。
 * 右下の角の半径は r、左下と右上の角の半径は rc。この 2 つの角の円弧と窓の左辺（上辺）を、半径 fillet の円弧でなめらかにつなぐ
 * （円の形と同じ作り）。
 * w = h = 2r で rc = r、shift = 0 のときは `notchPath(r, r, fillet)` の円と同じ形になる。rc = fillet のときは、つなぐ円弧が
 * 縦（横）の辺に直接つながる 1/4 円になる（縦横 1:1 の、膨らみのない角）
 */
export function menuNotchPath(
  w: number,
  h: number,
  r: number,
  rc: number,
  fillet = NOTCH_FILLET,
  shift = 0,
): string {
  r = Math.min(r, w / 2, h / 2);
  rc = Math.min(rc, w / 2, h / 2);
  if (r <= 0 || rc <= 0) return "";
  // 四角の辺。左辺と上辺は窓の外へ shift だけ出る
  const left = -shift;
  const top = -shift;
  const right = w - shift;
  const bottom = h - shift;
  const reach = rc + fillet;
  // 左辺（上辺）に接する半径 fillet の円弧の中心が、四角の角の円弧の中心から rc + fillet だけ離れる所を解く
  const yq = bottom - rc + Math.sqrt(reach * reach - (fillet - left - rc) ** 2);
  const xq = right - rc + Math.sqrt(reach * reach - (fillet - top - rc) ** 2);
  const t = rc / reach;
  const t1 = [left + rc + (fillet - left - rc) * t, bottom - rc + (yq - bottom + rc) * t];
  const t2 = [right - rc + (xq - right + rc) * t, top + rc + (fillet - top - rc) * t];
  return (
    `M${-OVERDRAW} ${-OVERDRAW} L${-OVERDRAW} ${f(yq)} L0 ${f(yq)} A${f(fillet)} ${f(fillet)} 0 0 1 ${f(t1[0])} ${f(t1[1])} ` +
    `A${f(rc)} ${f(rc)} 0 0 0 ${f(left + rc)} ${f(bottom)} L${f(right - r)} ${f(bottom)} A${f(r)} ${f(r)} 0 0 0 ${f(right)} ${f(bottom - r)} L${f(right)} ${f(top + rc)} ` +
    `A${f(rc)} ${f(rc)} 0 0 0 ${f(t2[0])} ${f(t2[1])} A${f(fillet)} ${f(fillet)} 0 0 1 ${f(xq)} 0 L${f(xq)} ${-OVERDRAW} Z`
  );
}

/** 角の凹み（md 未満と md 以上の 2 つ）の曲線と、描いたボタンの大きさ */
export function cornerNotches(corner: NotchCorner) {
  return [...document.querySelectorAll<SVGElement>(`[data-notch="${corner}"]`)].map((notch) => ({
    notch,
    path: notch.querySelector("path")!,
    button: Number(notch.dataset.button),
  }));
}

export type NotchCorner = "top-left" | "bottom-right";

/** 右下の凹みは、左上の形を上下左右に反転して使う（凹みの箱の中心を軸に反転するので、箱を右下の角に置けばよい） */
const CORNER_CLASS: Record<NotchCorner, string> = {
  "top-left": "top-0 left-0",
  "bottom-right": "right-0 bottom-0 -scale-100",
};

function Notch({
  button,
  corner,
  className,
}: {
  button: number;
  corner: NotchCorner;
  className: string;
}) {
  const r = button / 2 + NOTCH_GAP;
  const path = notchPath(r, r, NOTCH_FILLET);
  const size = 100;
  return (
    <svg
      aria-hidden
      width={size}
      height={size}
      viewBox={`0 0 ${size} ${size}`}
      data-notch={corner}
      data-button={button}
      className={`absolute overflow-visible fill-outer ${CORNER_CLASS[corner]} ${className}`}
      // 右下の凹みは、ボタンが出るまで見せない（ScrollTop）
      style={corner === "bottom-right" ? { opacity: 0 } : undefined}
    >
      <path d={path} data-final={path} />
    </svg>
  );
}

export function CornerNotch({ corner = "top-left" }: { corner?: NotchCorner }) {
  return (
    <>
      <Notch button={NOTCH_SMALL} corner={corner} className="md:hidden" />
      <Notch button={NOTCH_LARGE} corner={corner} className="max-md:hidden" />
    </>
  );
}
