import { cx } from "@/ui/variants";

/** 絵のテーマ。ファイル名の `{theme}` に入る。台本（studio/features.toml）の `looks` と同じにする */
const THEMES = ["light", "dark"] as const;

/** 番号の丸の色（背景は進み具合の色、数字はカードの色）。絵の上の丸（SVG）と本文の丸（[`Mark`]）で同じにする */
const MARK_FILL = "var(--progress)";
const MARK_TEXT = "var(--card)";

/** studio が撮るパネルの絵が、パネルの外に持つ余白（影の分。絵の画素）。バッジはこの余白の中から外側へ置く */
const PANEL_MARGIN = 24;
/** バッジとパネルの縁との間を空ける幅（絵の画素） */
const MARK_GAP = 10;

type Side = "top" | "bottom" | "left" | "right";

/**
 * 絵に振る番号: 番号、バッジを置く辺（絵の外側）、その辺に沿った位置（上下の辺は横、左右の辺は縦。絵の画素。左上が原点）、
 * 尾（テール）が指す先の横と縦。バッジは UI に被せず、絵の外側に置く。尾は細い線で、指す先に小さな点を置く。
 * バッジの大きさと外側の余白は絵の幅から決め、バッジも尾も絵と同じ縮尺で縮むので、幅が変わってもずれない
 */
type Marks = readonly (readonly [n: number, side: Side, along: number, toX: number, toY: number])[];

/** 絵の 1 か所を囲む丸: 中心の横と縦、半径（絵の画素） */
type Ring = readonly [cx: number, cy: number, r: number];

/** サイトのテーマに合う絵を出す（テーマごとの 2 枚のうち、見えないほうは読み込まない） */
export function ThemedImage({
  name,
  alt,
  width,
  height,
  className,
}: {
  name: string;
  alt: string;
  width: number;
  height: number;
  className?: string;
}) {
  return THEMES.map((theme) => (
    <img
      key={theme}
      src={`/features/${name}-${theme}.webp`}
      alt={alt}
      width={width}
      height={height}
      loading="lazy"
      decoding="async"
      // display: none の画像は、遅延読み込みでは取りに行かない
      className={cx(
        // 本文の img に付く上下の余白で絵がずれ、重ねたバッジや丸の位置と合わなくなるので、余白は付けない
        "m-0! h-auto w-full",
        theme === "light" ? "dark:hidden" : "hidden dark:block",
        className,
      )}
    />
  ));
}

/**
 * nyaw の実際の UI の絵。studio（`studio/features.toml`）が撮った、テーマごとの 2 枚（`public/features/<名前>-<テーマ>.webp`）
 * のうち、サイトのテーマに合うほうだけを、カードの中に載せて見せ、本文の左右の中央に置く（絵の地の色はカードの色にそろえてある）。
 * 絵は英語で固定する。`width` と `height` は絵の画素数で、読み込む前に場所を確保するために使う。絵はスクロールさせず、
 * 常に本文の幅に収まるよう縮める。`marks` を渡すと、絵の外側に番号のバッジと尾を描く
 * （本文の説明は [`Mark`] で同じバッジを付けて対応させる）。`ring` を渡すと、絵のその位置を丸で囲んで強調する
 */
export function Shot({
  name,
  alt,
  width,
  height,
  marks,
  ring,
}: {
  name: string;
  alt: string;
  width: number;
  height: number;
  marks?: Marks;
  ring?: Ring;
}) {
  // 幅の 2%（本文で 1 辺 20px ほど）を目安にして、読めなくなる小ささと、絵の余白に収まらない大きさを避ける
  const radius = Math.max(width * 0.021, 14);
  const edge = PANEL_MARGIN - MARK_GAP;
  const pad = marks ? Math.ceil(2 * radius - edge + 2) : 0;
  const [outerWidth, outerHeight] = [width + 2 * pad, height + 2 * pad];
  // バッジの中心。辺の外側に、バッジの内側の端がパネルの縁から MARK_GAP だけ離れるように置く
  const center = (side: Side, along: number): [number, number] =>
    side === "top"
      ? [along, edge - radius]
      : side === "bottom"
        ? [along, height - edge + radius]
        : side === "left"
          ? [edge - radius, along]
          : [width - edge + radius, along];
  return (
    <figure className="my-6 flex rounded-(--radius-xl) bg-card p-4 dark:bg-[black]">
      <div
        className="relative mx-auto w-full"
        style={{ maxWidth: outerWidth, aspectRatio: marks && `${outerWidth} / ${outerHeight}` }}
      >
        <div
          className={marks && "absolute"}
          style={
            marks && {
              left: `${(pad / outerWidth) * 100}%`,
              top: `${(pad / outerHeight) * 100}%`,
              width: `${(width / outerWidth) * 100}%`,
            }
          }
        >
          <ThemedImage name={name} alt={alt} width={width} height={height} />
        </div>
        {(marks || ring) && (
          <svg
            aria-hidden
            viewBox={`${-pad} ${-pad} ${outerWidth} ${outerHeight}`}
            className="pointer-events-none absolute inset-0 h-full w-full"
          >
            {ring && (
              <circle
                cx={ring[0]}
                cy={ring[1]}
                r={ring[2]}
                fill="none"
                stroke={MARK_FILL}
                strokeWidth={ring[2] * 0.14}
              />
            )}
            {marks?.map(([n, side, along, toX, toY]) => {
              const [x, y] = center(side, along);
              return (
                <g key={n}>
                  <line
                    x1={x}
                    y1={y}
                    x2={toX}
                    y2={toY}
                    stroke={MARK_FILL}
                    strokeWidth={radius * 0.16}
                    strokeLinecap="round"
                  />
                  <circle cx={toX} cy={toY} r={radius * 0.22} fill={MARK_FILL} />
                  <circle cx={x} cy={y} r={radius} fill={MARK_FILL} />
                  <text
                    x={x}
                    y={y}
                    fill={MARK_TEXT}
                    fontSize={radius * 1.2}
                    fontWeight={700}
                    textAnchor="middle"
                    dominantBaseline="central"
                  >
                    {n}
                  </text>
                </g>
              );
            })}
          </svg>
        )}
      </div>
    </figure>
  );
}

/** 本文の中の番号のバッジ。[`Shot`] の `marks` のバッジと同じ見た目で、絵の番号と説明を対応させる */
export function Mark({ n }: { n: number }) {
  return (
    <span
      aria-label={String(n)}
      style={{ backgroundColor: MARK_FILL, color: MARK_TEXT }}
      className="mr-1 inline-flex size-[1.5em] items-center justify-center rounded-full align-middle text-[0.8em] leading-none font-bold"
    >
      {n}
    </span>
  );
}
