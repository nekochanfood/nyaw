import { MarkLayer, type Marks, markMetrics, type Rect, type Ring } from "@/docs/Marks";
import { cx } from "@/ui/variants";

/** 画像を表示する */
export function ShotImage({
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
  return (
    <img
      src={`/features/${name}-light.webp`}
      alt={alt}
      width={width}
      height={height}
      loading="lazy"
      decoding="async"
      // 本文の img に付く上下の余白で画像がずれ、重ねたバッジやリングの位置と合わなくなるため、余白は付けない
      className={cx("m-0! h-auto w-full", className)}
    />
  );
}

/**
 * nyaw の実際の UI スクリーンショット。studio（`studio/features.toml`）で書き出した画像（`public/features/<名前>-light.webp`）
 * をカード内に載せて表示し、本文の左右中央に配置する（画像の背景色はカードの色に統一してある）。
 * 画像は英語で固定する。`width` と `height` は画像のピクセル数で、読み込み前に領域を確保するために使う。画像はスクロールさせず、
 * 常に本文の幅に収まるよう縮小する。
 * - `marks`: 画像の外側に番号バッジとテールを描画する（コンポーネントは Marks.tsx。本文の説明は `Mark` で同じバッジを付けて対応させる）
 * - `anchor`: 番号 `n` のバッジを見出しの id `<anchor><n>` へのリンクにする
 * - `ring`: 画像の指定位置をリングで囲んで強調する
 * - `rect`: 画像の指定位置を角丸矩形で囲んで強調する
 * - `bleed`: 画像の下端をカードの下端に揃え、はみ出す分をカードの角丸でクリッピングする（ズームして途中で切れる画像をカードの縁で切るため）
 */
export function Shot({
  name,
  alt,
  width,
  height,
  marks,
  ring,
  rect,
  anchor,
  bleed,
}: {
  name: string;
  alt: string;
  width: number;
  height: number;
  marks?: Marks;
  ring?: Ring;
  rect?: Rect;
  anchor?: string;
  bleed?: boolean;
}) {
  const { pad } = markMetrics(width, Boolean(marks));
  const padBottom = bleed ? 0 : pad;
  const [outerWidth, outerHeight] = [width + 2 * pad, height + pad + padBottom];
  return (
    <figure
      className={cx(
        "my-4 flex rounded-(--radius-xl) bg-card p-2.5 sm:my-5 sm:p-4",
        bleed && "overflow-hidden pb-0 sm:pb-0",
      )}
    >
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
          <ShotImage name={name} alt={alt} width={width} height={height} />
        </div>
        {(marks || ring || rect) && (
          <MarkLayer
            width={width}
            height={height}
            marks={marks}
            ring={ring}
            rect={rect}
            anchor={anchor}
            bleed={bleed}
          />
        )}
      </div>
    </figure>
  );
}
