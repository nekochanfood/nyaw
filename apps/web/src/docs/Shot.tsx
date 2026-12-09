import { MarkLayer, type Marks, markMetrics, type Ring } from "@/docs/Marks";
import { cx } from "@/ui/variants";

/** 絵のテーマ。ファイル名の `{theme}` に入る。台本（studio/features.toml）の `looks` と同じにする */
const THEMES = ["light", "dark"] as const;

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
 * 常に本文の幅に収まるよう縮める。
 * - `marks`: 絵の外側に、番号のバッジと尾を描く（部品は Marks.tsx。本文の説明は `Mark` で同じバッジを付けて対応させる）
 * - `anchor`: 番号 `n` のバッジを、見出しの id `<anchor><n>` へのリンクにする
 * - `ring`: 絵のその位置を丸で囲んで強調する
 */
export function Shot({
  name,
  alt,
  width,
  height,
  marks,
  ring,
  anchor,
}: {
  name: string;
  alt: string;
  width: number;
  height: number;
  marks?: Marks;
  ring?: Ring;
  anchor?: string;
}) {
  const { pad } = markMetrics(width, Boolean(marks));
  const [outerWidth, outerHeight] = [width + 2 * pad, height + 2 * pad];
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
          <MarkLayer width={width} height={height} marks={marks} ring={ring} anchor={anchor} />
        )}
      </div>
    </figure>
  );
}
