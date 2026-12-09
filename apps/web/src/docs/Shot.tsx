import { cx } from "@/ui/variants";

/** 絵のテーマ。ファイル名の `{theme}` に入る。台本（studio/features.toml）の `looks` と同じにする */
const THEMES = ["light", "dark"] as const;

/**
 * nyaw の実際の UI の絵。studio（`studio/features.toml`）が撮った、テーマごとの 2 枚（`public/features/<名前>-<テーマ>.webp`）
 * のうち、サイトのテーマに合うほうだけを、カードの中に載せて見せ、本文の左右の中央に置く（絵の地の色はカードの色にそろえてある）。絵は英語で固定する。`width` と `height` は
 * 絵の画素数で、読み込む前に場所を確保するために使う（絵は本文の幅に収まるよう縮む）
 */
export function Shot({
  name,
  alt,
  width,
  height,
}: {
  name: string;
  alt: string;
  width: number;
  height: number;
}) {
  return (
    <figure className="my-6 flex justify-center rounded-(--radius-xl) bg-card p-4 dark:bg-[black]">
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
          className={cx(
            "h-auto max-w-full",
            theme === "light" ? "dark:hidden" : "hidden dark:block",
          )}
        />
      ))}
    </figure>
  );
}
