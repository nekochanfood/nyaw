import { useNavigate } from "@tanstack/react-router";

import { Digit } from "@/docs/Digit";
import { scrollToAnchor } from "@/motion/useSmoothScroll";

/*
  画像（Shot）に振る番号のコンポーネント: 画像の上に重ねる SVG のバッジ（MarkBadge）、テール（MarkTail）、リング（MarkRing）と、
  それを並べるレイヤー（MarkLayer）、本文中の同じ見た目のバッジ（Mark）
*/

/** 番号円の色（背景は進み具合の色、数字はカードの色）。画像上のバッジ（SVG）と本文のバッジ（[`Mark`]）で統一する */
const MARK_FILL = "var(--progress)";
const MARK_TEXT = "var(--card)";

/** studio が書き出すパネル画像が、パネルの外に持つ余白（影の分。画像のピクセル）。バッジはこの余白の中から外側へ配置する */
const PANEL_MARGIN = 24;
/** バッジとパネルの縁との間を空ける幅（画像のピクセル） */
const MARK_GAP = 10;
/** パネルの縁から、バッジの内側の端までの位置（画像のピクセル。画像の縁から内側へ） */
const EDGE = PANEL_MARGIN - MARK_GAP;

type Side = "top" | "bottom" | "left" | "right";

/**
 * 画像に振る番号: 番号、バッジを置く辺（画像の外側）、その辺に沿った位置（上下の辺は横、左右の辺は縦。画像のピクセル。左上が原点）、
 * テールが指す先の横と縦。バッジは UI に被せず、画像の外側に配置する。テールは細い線で、指す先に小さなドットを置く。
 * バッジの大きさと外側の余白は画像の幅から決め、バッジもテールも画像と同じ縮尺で縮むため、幅が変わってもずれない。
 * 6番目に `true` を渡すと、テールが破線になる（裏側にある要素を示すとき用）
 */
export type Marks = readonly (readonly [
  n: number,
  side: Side,
  along: number,
  toX: number,
  toY: number,
  dashed?: true,
])[];

/** 画像の1か所を囲む円: 中心の横と縦、半径（画像のピクセル） */
export type Ring = readonly [cx: number, cy: number, r: number];

/** 画像の1か所を囲む角丸矩形: 左上の横と縦、幅と高さ、角丸の半径（画像のピクセル） */
export type Rect = readonly [x: number, y: number, w: number, h: number, rx?: number];

/**
 * 番号を振る画像の寸法（画像のピクセル）。バッジの半径は幅の2%（本文で1辺20px ほど）を目安にし、読めなくなる小ささを避ける。
 * `pad` はバッジを画像の外側へ配置するために画像の周囲へ足す余白で、バッジが画像の余白（影の分）を越えて出る分
 */
export function markMetrics(width: number, marked: boolean) {
  const radius = Math.max(width * 0.021, 14);
  return { radius, pad: marked ? Math.ceil(2 * radius - EDGE + 2) : 0 };
}

/** SVG のバッジ: 中心 `(x, y)`、半径 `r` の丸に番号 */
function MarkBadge({ n, x, y, r }: { n: number; x: number; y: number; r: number }) {
  return (
    <>
      <circle cx={x} cy={y} r={r} fill={MARK_FILL} />
      <Digit
        n={n}
        x={x - r * 0.65}
        y={y - r * 0.65}
        size={r * 1.3}
        style={{ color: MARK_TEXT }}
        svgFallback={{ x, y, fill: MARK_TEXT, fontSize: r * 1.2 }}
      />
    </>
  );
}

/** SVG のテール: バッジの中心 `(x, y)` から、指す先 `(toX, toY)` まで細い線を引き、先に小さなドットを置く。`r` はバッジの半径。`dashed` で破線にする */
function MarkTail({
  x,
  y,
  toX,
  toY,
  r,
  dashed,
}: {
  x: number;
  y: number;
  toX: number;
  toY: number;
  r: number;
  dashed?: boolean;
}) {
  // 破線の先の円は中が空なので、線が円の中へ入らないよう、円の縁で止める
  const dot = r * 0.22;
  const length = Math.hypot(toX - x, toY - y);
  const stop = dashed && length > 0 ? (length - dot - r * 0.06) / length : 1;
  return (
    <>
      <line
        x1={x}
        y1={y}
        x2={x + (toX - x) * stop}
        y2={y + (toY - y) * stop}
        stroke={MARK_FILL}
        strokeWidth={r * 0.16}
        strokeLinecap="round"
        strokeDasharray={dashed ? `${r * 0.35} ${r * 0.3}` : undefined}
      />
      <circle
        cx={toX}
        cy={toY}
        r={dot}
        fill={dashed ? "none" : MARK_FILL}
        stroke={dashed ? MARK_FILL : undefined}
        strokeWidth={dashed ? r * 0.12 : undefined}
      />
    </>
  );
}

/** SVG のリング: 画像の1か所を囲んで強調する */
function MarkRing({ ring: [cx, cy, r] }: { ring: Ring }) {
  return <circle cx={cx} cy={cy} r={r} fill="none" stroke={MARK_FILL} strokeWidth={r * 0.14} />;
}

/** SVG の角丸矩形: 画像の1か所を囲んで強調する */
function MarkRect({ rect: [x, y, w, h, rx = 0], r }: { rect: Rect; r: number }) {
  return (
    <rect
      x={x}
      y={y}
      width={w}
      height={h}
      rx={rx}
      fill="none"
      stroke={MARK_FILL}
      strokeWidth={Math.min(Math.min(w, h) * 0.06, r * 0.22)}
    />
  );
}

/** 辺の外側のバッジの中心。バッジの内側の端が、パネルの縁から MARK_GAP だけ離れる */
function badgeCenter(
  side: Side,
  along: number,
  [width, height]: [number, number],
  radius: number,
): [number, number] {
  switch (side) {
    case "top":
      return [along, EDGE - radius];
    case "bottom":
      return [along, height - EDGE + radius];
    case "left":
      return [EDGE - radius, along];
    case "right":
      return [width - EDGE + radius, along];
  }
}

/**
 * 画像（`width` × `height` のピクセル）の上に重ねるレイヤー。テールとバッジ（`marks`）とリング（`ring`）を描画する。画像の外側の余白（[`markMetrics`] の
 * `pad`）も含めて、画像と同じ縮尺で、画像を載せた枠いっぱいに広がる。`anchor` を渡すと、番号 `n` のバッジとテールは、
 * 見出しの id `<anchor><n>` へのリンクになる（押すと、その番号の説明へ移る）
 */
export function MarkLayer({
  width,
  height,
  marks,
  ring,
  rect,
  anchor,
  bleed,
}: {
  width: number;
  height: number;
  marks?: Marks;
  ring?: Ring;
  rect?: Rect;
  anchor?: string;
  bleed?: boolean;
}) {
  const navigate = useNavigate();
  const { radius, pad } = markMetrics(width, Boolean(marks));
  const padBottom = bleed ? 0 : pad;
  return (
    <svg
      aria-hidden={anchor === undefined || !marks?.length ? true : undefined}
      viewBox={`${-pad} ${-pad} ${width + 2 * pad} ${height + pad + padBottom}`}
      className="pointer-events-none absolute inset-0 h-full w-full"
    >
      {(ring || rect) && (
        <g aria-hidden>
          {ring && <MarkRing ring={ring} />}
          {rect && <MarkRect rect={rect} r={radius} />}
        </g>
      )}
      {marks?.map((mark) => {
        const [n, side, along, toX, toY, dashed] = mark;
        const [x, y] = badgeCenter(side, along, [width, height], radius);
        const pin = (
          <g aria-hidden>
            <MarkTail x={x} y={y} toX={toX} toY={toY} r={radius} dashed={dashed} />
            <MarkBadge n={n} x={x} y={y} r={radius} />
          </g>
        );
        return anchor === undefined ? (
          <g key={n}>{pin}</g>
        ) : (
          // 層は押せないようにしてあるので、リンクだけ押せるようにする
          <a
            key={n}
            href={`#${anchor}${n}`}
            aria-label={String(n)}
            onClick={(event) => {
              if (
                event.metaKey ||
                event.ctrlKey ||
                event.shiftKey ||
                event.altKey ||
                event.button !== 0
              )
                return;
              if (scrollToAnchor(`${anchor}${n}`)) {
                event.preventDefault();
                void navigate({
                  to: ".",
                  hash: `${anchor}${n}`,
                  resetScroll: false,
                  hashScrollIntoView: false,
                });
              }
            }}
            // 本文のリンクの下線（#nd-page a）が、バッジの数字に付かないようにする
            style={{ pointerEvents: "auto", textDecoration: "none" }}
            className="cursor-pointer hover:opacity-75"
          >
            {pin}
          </a>
        );
      })}
    </svg>
  );
}

/** 本文中の番号バッジ。画像上のバッジと同じ色で、画像の番号と説明を対応させる。大きさは本文のほかのバッジ（--docs-badge）と統一する */
export function Mark({ n }: { n: number }) {
  return (
    <span
      style={{ backgroundColor: MARK_FILL, color: MARK_TEXT }}
      className="me-(--docs-badge-gap) inline-flex size-(--docs-badge) -translate-y-[0.06em] items-center justify-center rounded-full align-middle"
    >
      <Digit n={n} size="0.9375rem" />
    </span>
  );
}
