/**
 * 本文のカードの左上の角（右下の角は、ページの先頭へ戻るボタン。ScrollTop。右上の角は、ドキュメントの見出しの一覧。OutlineCorner）を、ボタンの形にえぐる。えぐった所は黒い外枠の色で塗り、カードの縁がボタンの周りを
 * 空き（GAP）を空けて囲み、両端はなめらかに左辺と上辺へつながる。
 * 形は、ボタンの円（半径 R = ボタンの半径 + GAP）を左辺と上辺に接する (R, R) に置き、左辺と上辺のそれぞれと、円に外から接する
 * 半径 FILLET の円弧でつなぐ（左辺と上辺の中間を通る対角線について対称）。ボタンはこの円の中心に置く（Header）。
 * 初期表示は styles.css の --notch-button と同じ大きさで描く。描画後は CornerSlot がボタンの実寸に合わせる。
 * 登場の動き（Header）では、形そのものは動かさず、ボタンの今の位置と大きさから `notchPath` で曲線を毎フレーム計算し直す
 */
/** 初期表示のボタンの大きさ（px）。styles.css の --notch-button と合わせる */
const NOTCH_SMALL = 48;
const NOTCH_LARGE = 56;
export const NOTCH_GAP = 8;
export const NOTCH_FILLET = 12;
const OVERDRAW = 40;
const f = (n: number) => n.toFixed(2);

/** 上辺から降りてくる途中の、並びの最後のボタン。`step` は左隣の円の中心からの横の距離、`y` は円の中心の高さ（上辺が0） */
type Drop = { step: number; y: number };

/**
 * 降りてくるボタンの円のノッチ。左隣の円 `prev` とは、2つの円に下から接する円弧で滑らかにつなぐ。つなぐ円弧は、降りるほど大きくして、
 * 降りきると平らな直線にする（隣と同じ高さでは、横に長いノッチの下辺と同じ）。`pocket` は、左隣の円を上辺へつなぐ円弧の中心。
 * 円がまだこの円弧に届いていない間は、離れたノッチ（`apart`）にする。上辺から出ていなければ null
 */
function dropPath(
  prev: [number, number],
  radius: number,
  fillet: number,
  pocket: [number, number],
  { step, y }: Drop,
): string | { apart: string } | null {
  if (y <= -radius) return null;
  const x = prev[0] + step;
  const down = Math.min(Math.max(y / prev[1], 0), 1);
  // 上辺の右側へつなぐ
  const end = fillet * down;
  const k = radius + end;
  const reach = Math.sqrt(k * k - (y - end) ** 2);
  const arc = `A${f(radius)} ${f(radius)} 0 0 0 `;
  if (Math.hypot(pocket[0] - x, pocket[1] - y) >= radius + fillet)
    return {
      apart: `M${f(x - reach)} ${-OVERDRAW} L${f(x - reach)} 0 ${arc}${f(x + reach)} 0 L${f(x + reach)} ${-OVERDRAW} Z`,
    };
  const tail =
    `${arc}${f(x + (reach * radius) / k)} ${f(y + ((end - y) * radius) / k)} ` +
    `A${f(end)} ${f(end)} 0 0 1 ${f(x + reach)} 0 L${f(x + reach)} ${-OVERDRAW} Z`;
  // 2つの円の中心を結ぶ向きと、下向きの法線
  const d = Math.hypot(step, y - prev[1]);
  const [ux, uy] = [step / d, (y - prev[1]) / d];
  const [nx, ny] = [-uy, ux];
  if (down === 1)
    return `${arc}${f(prev[0] + nx * radius)} ${f(prev[1] + ny * radius)} L${f(x + nx * radius)} ${f(y + ny * radius)} ${tail}`;
  const join = fillet / (1 - down);
  // つなぐ円弧の中心は、どちらの円の中心からも radius + join の所
  const side = d / 2 / (radius + join);
  const depth = Math.sqrt(1 - side * side);
  const point = (cx: number, cy: number, sign: number) =>
    `${f(cx + (nx * depth + ux * side * sign) * radius)} ${f(cy + (ny * depth + uy * side * sign) * radius)}`;
  return `${arc}${point(prev[0], prev[1], 1)} A${f(join)} ${f(join)} 0 0 1 ${point(x, y, -1)} ${tail}`;
}

/**
 * 円（中心が左辺と上辺から対角線上に `center` の位置、半径 `radius`）を囲むノッチの曲線。`fillet` は左辺と上辺へつなぐ円弧の半径。
 * 円が角から離れているとき（`center` が0に近い、または負）は、つなぐ円弧が作れないため、円が左辺と上辺を切る形になる。
 * `fillet` に0を渡すとその形になるため、呼び出し側は `center` に合わせて `fillet` を0から増やせば、形が途切れずに変化する。
 * `extend` が正のときは、円を上辺に沿って `extend` だけ引き伸ばした角丸の長い形（円と同じ半径の半円を両端に持つ）にする（ホバーで伸びるボタンのノッチ）。
 * `drop` は、その右に上から降りてくるボタン（`dropPath`）。
 * 円がカード領域に届いていないときは空文字列を返す
 */
export function notchPath(
  center: number,
  radius: number,
  fillet: number,
  extend = 0,
  drop?: Drop,
): string {
  const k = radius + fillet;
  const gap = center - fillet;
  if (radius <= 0 || k * k <= gap * gap) return "";
  // 左辺に接する円弧の中心 Q = (fillet, y)。円の中心との距離が radius + fillet になる y を解く
  const y = center + Math.sqrt(k * k - gap * gap);
  // 円と円弧の接点（左辺側）と、対角線について対称な上辺側
  const x1 = center + ((fillet - center) * radius) / k;
  const y1 = center + ((y - center) * radius) / k;
  // 接点が入れ替わるほど円が角に近いときは、つなぐ円弧を使わない（円が左辺と上辺を切る形も作れないときは、何も描かない）
  if (x1 >= y1) return fillet > 0 ? notchPath(center, radius, 0, extend, drop) : "";
  if (drop) {
    const join = dropPath([extend + center, center], radius, fillet, [extend + y, fillet], drop);
    if (!join) return notchPath(center, radius, fillet, extend);
    const open = `M${-OVERDRAW} ${-OVERDRAW} L${-OVERDRAW} ${f(y)} L0 ${f(y)} A${f(fillet)} ${f(fillet)} 0 0 1 ${f(x1)} ${f(y1)} `;
    const line =
      extend > 0
        ? `A${f(radius)} ${f(radius)} 0 0 0 ${f(center)} ${f(center + radius)} L${f(center + extend)} ${f(center + radius)} `
        : "";
    return typeof join === "string"
      ? open + line + join
      : `${notchPath(center, radius, fillet, extend)} ${join.apart}`;
  }
  if (extend > 0) {
    // 左の半円の下端から、右の半円の下端まで直線でつなぐ。右側は、上辺へつなぐ円弧も extend だけ右へずれる
    return (
      `M${-OVERDRAW} ${-OVERDRAW} L${-OVERDRAW} ${f(y)} L0 ${f(y)} A${f(fillet)} ${f(fillet)} 0 0 1 ${f(x1)} ${f(y1)} ` +
      `A${f(radius)} ${f(radius)} 0 0 0 ${f(center)} ${f(center + radius)} L${f(center + extend)} ${f(center + radius)} ` +
      `A${f(radius)} ${f(radius)} 0 0 0 ${f(extend + y1)} ${f(x1)} A${f(fillet)} ${f(fillet)} 0 0 1 ${f(extend + y)} 0 L${f(extend + y)} ${-OVERDRAW} Z`
    );
  }
  // 左と上の外側へ OVERDRAW だけはみ出して描画する。外側は黒い外枠なので、はみ出しても見えず、カードの縁に隙間を出さない
  return (
    `M${-OVERDRAW} ${-OVERDRAW} L${-OVERDRAW} ${f(y)} L0 ${f(y)} A${f(fillet)} ${f(fillet)} 0 0 1 ${f(x1)} ${f(y1)} ` +
    `A${f(radius)} ${f(radius)} 0 0 0 ${f(y1)} ${f(x1)} A${f(fillet)} ${f(fillet)} 0 0 1 ${f(y)} 0 L${f(y)} ${-OVERDRAW} Z`
  );
}

/** ノッチの曲線だけ（左辺に着く点から上辺に着く点まで）の path。曲線をたどって点を取得するために使う。カード領域に届かないときは空文字列 */
export function notchCurve(center: number, radius: number, fillet: number, extend = 0): string {
  const d = notchPath(center, radius, fillet, extend);
  return d && `M${d.slice(d.indexOf("L0 ") + 1, d.lastIndexOf(" L"))}`;
}

/** 角のノッチ（md 未満と md 以上の2つ）の曲線と、描画したボタンのサイズ */
export function cornerNotches(corner: NotchCorner) {
  return [...document.querySelectorAll<SVGElement>(`[data-notch="${corner}"]`)].map((notch) => ({
    notch,
    path: notch.querySelector("path")!,
    get button() {
      return Number(notch.dataset.button);
    },
  }));
}

/** 凹みを上辺に沿って伸ばす長さ（px）。角のボタンが円より横に長いときや、横に並ぶときに伸ばす（setNotchExtend） */
export const notchExtend = (notch: SVGElement) => Number(notch.dataset.extend ?? 0);

/** 並びの最後のボタンが降りている度合い（0で上辺の外、1で定位置）。降りきったボタンは notchExtend に含める */
const notchDrop = (notch: SVGElement) =>
  notch.dataset.drop === undefined ? undefined : Number(notch.dataset.drop);

/**
 * 今の並びの凹みの形。`scale` は並びの長さの倍率、`stretch` はさらに伸ばす長さ（px）。
 * `last` を渡すと、降りきっている最後のボタンを、その度合いまで戻した形にする。
 * 角のボタンの動き（cornerMotion）とメニュー（menuMotion）が、円の位置と大きさを変えて描くのに使う
 */
export function rowNotchPath(
  notch: SVGElement,
  center: number,
  radius: number,
  fillet: number,
  scale = 1,
  stretch = 0,
  last = 1,
) {
  const size = Number(notch.dataset.button) + NOTCH_GAP;
  const step = size * scale;
  const back = last !== 1 && notchDrop(notch) === undefined && notchExtend(notch) >= size;
  const drop = back ? last : notchDrop(notch);
  return notchPath(
    center,
    radius,
    fillet,
    (notchExtend(notch) - (back ? size : 0)) * scale + stretch,
    drop === undefined ? undefined : { step, y: drop * (center + radius) - radius },
  );
}

/** 定位置のノッチ形状を、ボタンのサイズと並びから再計算する。メニューが描画している間（data-held）は、形状だけを保持する */
export function refreshNotch(notch: SVGElement) {
  const path = notch.querySelector("path")!;
  const r = Number(notch.dataset.button) / 2 + NOTCH_GAP;
  path.dataset.final = rowNotchPath(notch, r, r, NOTCH_FILLET);
  if (notch.dataset.held === undefined) path.setAttribute("d", path.dataset.final);
}

/** 凹みを、上辺に沿って `extend` だけ伸ばす。`drop` は、その先に降りてくる途中のボタンの度合い */
export function setNotchExtend(corner: NotchCorner, extend: number, drop?: number) {
  for (const { notch } of cornerNotches(corner)) {
    notch.dataset.extend = String(Math.max(extend, 0));
    if (drop === undefined) delete notch.dataset.drop;
    else notch.dataset.drop = String(drop);
    refreshNotch(notch);
  }
}

export type NotchCorner = "top-left" | "top-right" | "bottom-right";

/** 左上以外のノッチは、左上の形状を反転して使う（ノッチのコンテナの中心を軸に反転するため、コンテナをその角に配置すればよい） */
const CORNER_CLASS: Record<NotchCorner, string> = {
  "top-left": "top-0 left-0",
  "top-right": "top-0 right-0 -scale-x-100",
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
      // 左上のほかの凹みは、ボタンが出るまで見せない（ScrollTop、OutlineCorner）。右下は、カードの外へのはみ出しは縁のすき間を消す分（2px）だけにして、
      // 下に続くフッターの要素を覆わない（反転しているので、はみ出す側は左と上に指定する）
      style={
        corner === "bottom-right"
          ? { opacity: 0, clipPath: "inset(-2px -1000px -1000px -2px)" }
          : corner === "top-right"
            ? { opacity: 0 }
            : undefined
      }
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
