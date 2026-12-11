import { useNavigate } from "@tanstack/react-router";

import { Digit } from "@/docs/Digit";
import { scrollToAnchor } from "@/motion/useSmoothScroll";

/*
  絵（Shot）に振る番号の部品: 絵の上に重ねる SVG のバッジ（MarkBadge）、尾（MarkTail）、丸（MarkRing）と、
  それを並べる層（MarkLayer）、本文の中の同じ見た目のバッジ（Mark）
*/

/** 番号の丸の色（背景は進み具合の色、数字はカードの色）。絵の上のバッジ（SVG）と本文のバッジ（[`Mark`]）で同じにする */
const MARK_FILL = "var(--progress)";
const MARK_TEXT = "var(--card)";

/** studio が撮るパネルの絵が、パネルの外に持つ余白（影の分。絵の画素）。バッジはこの余白の中から外側へ置く */
const PANEL_MARGIN = 24;
/** バッジとパネルの縁との間を空ける幅（絵の画素） */
const MARK_GAP = 10;
/** パネルの縁から、バッジの内側の端までの位置（絵の画素。絵の縁から内側へ） */
const EDGE = PANEL_MARGIN - MARK_GAP;

type Side = "top" | "bottom" | "left" | "right";

/**
 * 絵に振る番号: 番号、バッジを置く辺（絵の外側）、その辺に沿った位置（上下の辺は横、左右の辺は縦。絵の画素。左上が原点）、
 * 尾（テール）が指す先の横と縦。バッジは UI に被せず、絵の外側に置く。尾は細い線で、指す先に小さな点を置く。
 * バッジの大きさと外側の余白は絵の幅から決め、バッジも尾も絵と同じ縮尺で縮むので、幅が変わってもずれない。
 * 6 番目に `true` を渡すと、尾が破線になる（裏側にある部品を示すとき用）
 */
export type Marks = readonly (readonly [
  n: number,
  side: Side,
  along: number,
  toX: number,
  toY: number,
  dashed?: true,
])[];

/** 絵の 1 か所を囲む丸: 中心の横と縦、半径（絵の画素） */
export type Ring = readonly [cx: number, cy: number, r: number];

/** 絵の 1 か所を囲む角丸の四角: 左上の横と縦、幅と高さ、角丸の半径（絵の画素） */
export type Rect = readonly [x: number, y: number, w: number, h: number, rx?: number];

/**
 * 番号を振る絵の寸法（絵の画素）。バッジの半径は、幅の 2%（本文で 1 辺 20px ほど）を目安にして、読めなくなる小ささを避ける。
 * `pad` は、バッジを絵の外側へ置くために絵のまわりへ足す余白で、バッジが絵の余白（影の分）を越えて出る分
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

/** SVG の尾: バッジの中心 `(x, y)` から、指す先 `(toX, toY)` まで細い線を引き、先に小さな点を置く。`r` はバッジの半径。`dashed` で破線にする */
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

/** SVG の丸: 絵の 1 か所を囲んで強調する */
function MarkRing({ ring: [cx, cy, r] }: { ring: Ring }) {
  return <circle cx={cx} cy={cy} r={r} fill="none" stroke={MARK_FILL} strokeWidth={r * 0.14} />;
}

/** SVG の角丸四角: 絵の 1 か所を囲んで強調する */
function MarkRect({ rect: [x, y, w, h, rx = 0] }: { rect: Rect }) {
  return (
    <rect
      x={x}
      y={y}
      width={w}
      height={h}
      rx={rx}
      fill="none"
      stroke={MARK_FILL}
      strokeWidth={Math.min(w, h) * 0.06}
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
 * 絵（`width` × `height` の画素）の上に重ねる層。尾とバッジ（`marks`）と丸（`ring`）を描く。絵の外側の余白（[`markMetrics`] の
 * `pad`）も含めて、絵と同じ縮尺で、絵を載せた枠いっぱいに広がる。`anchor` を渡すと、番号 `n` のバッジと尾は、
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
          {rect && <MarkRect rect={rect} />}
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

/** 本文の中の番号のバッジ。絵の上のバッジと同じ色で、絵の番号と説明を対応させる。大きさは本文のほかの印（--docs-badge）にそろえる */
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
