import { cx } from "@/ui/variants";

/** 絵のテーマ。ファイル名の `{theme}` に入る。台本（studio/features.toml）の `looks` と同じにする */
const THEMES = ["light", "dark"] as const;

/** 番号の丸の色（背景は進み具合の色、数字はカードの色）。絵の上の丸（SVG）と本文の丸（[`Mark`]）で同じにする */
const MARK_FILL = "var(--progress)";
const MARK_TEXT = "var(--card)";

/** 絵の上に振る番号: 番号、絵の中の位置（絵の画素。左上が原点）の横と縦 */
type Marks = readonly (readonly [n: number, x: number, y: number])[];

/**
 * nyaw の実際の UI の絵。studio（`studio/features.toml`）が撮った、テーマごとの 2 枚（`public/features/<名前>-<テーマ>.webp`）
 * のうち、サイトのテーマに合うほうだけを、カードの中に載せて見せ、本文の左右の中央に置く（絵の地の色はカードの色にそろえてある）。
 * 絵は英語で固定する。`width` と `height` は絵の画素数で、読み込む前に場所を確保するために使う（絵は本文の幅に収まるよう縮む）。
 * `marks` を渡すと、その位置に番号の丸を重ねる（本文の説明は [`Mark`] で同じ丸を付けて対応させる）。丸を重ねた絵は、
 * 縮めすぎると番号が読めなくなるので、本文の幅が狭いときは縮めずに横へ動かして見る
 */
export function Shot({
  name,
  alt,
  width,
  height,
  marks,
}: {
  name: string;
  alt: string;
  width: number;
  height: number;
  marks?: Marks;
}) {
  const radius = Math.max(width * 0.0135, 14);
  return (
    <figure className="my-6 flex overflow-x-auto rounded-(--radius-xl) bg-card p-4 dark:bg-[black]">
      <div
        className="relative mx-auto w-full shrink-0"
        style={{ maxWidth: width, minWidth: marks && width * 0.3 }}
      >
        {THEMES.map((theme) => (
          <img
            key={theme}
            src={`/features/${name}-${theme}.webp`}
            alt={alt}
            width={width}
            height={height}
            loading="lazy"
            decoding="async"
            // 見えないほうは読み込まない（display: none の画像は、遅延読み込みでは取りに行かない）
            className={cx("h-auto w-full", theme === "light" ? "dark:hidden" : "hidden dark:block")}
          />
        ))}
        {marks && (
          <svg
            aria-hidden
            viewBox={`0 0 ${width} ${height}`}
            className="pointer-events-none absolute inset-0 h-full w-full"
          >
            {marks.map(([n, x, y]) => (
              <g key={n}>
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
            ))}
          </svg>
        )}
      </div>
    </figure>
  );
}

/** 本文の中の番号の丸。[`Shot`] の `marks` の丸と同じ見た目で、絵の番号と説明を対応させる */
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
