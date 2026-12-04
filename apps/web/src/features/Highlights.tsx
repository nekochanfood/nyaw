import { CaretLeftIcon, CaretRightIcon, StarIcon } from "@phosphor-icons/react";
import useEmblaCarousel from "embla-carousel-react";
import { WheelGesturesPlugin } from "embla-carousel-wheel-gestures";
import { useCallback, useEffect, useState } from "react";

import { useT } from "@/i18n/index";
import { reducedMotion } from "@/motion/reducedMotion";
import { buttonClass, cx, decorIconClass } from "@/ui/variants";

// ponytail: 中身はまだ仮。機能が決まったら、スライドごとに絵、アイコン、文言のキーを持たせる
const SLIDES = 5;

/**
 * スライドの幅（列に対する割合）と、前のスライドとの隙間（左の余白）。隙間の分は並びを左へずらして打ち消し、端のスライドの
 * 絵を列の左右の端にそろえる（gapOffset）。下の説明も同じ組で置き、列の左端に止めたスライドと幅をそろえる
 */
const slideWidth = "w-[90%] pl-6 md:pl-8 lg:w-[75%]";
const gapOffset = "-ml-6 md:-ml-8";

/**
 * 機能ページの特徴のカルーセル。見出しの下に、特徴の絵（16:9）を横に並べ、選んだものを列の左端に止める。最後のほうの
 * スライドは、右に空きを出さず、最後のスライドを列の右端にくっつける。スワイプ、ドラッグ、タッチパッドの横のスワイプは
 * Embla Carousel が受け持ち、スライドごとにぴったり止める（途中で止めず、飛ばさない）。列の外へはみ出したスライドは、
 * 絵と同じ角丸の枠で切り取る。アイコン、題名、説明は絵の下の左に 1 組だけ置き、選んだスライドのものに替える。キーボード
 * では見出しの横の前後のボタンで動かす
 */
export function Highlights() {
  const t = useT("features");
  // タッチパッドの横のスワイプ（ホイールの横の動き）でも、ドラッグと同じく動かして止める
  const [plugins] = useState(() => [WheelGesturesPlugin({ forceWheelAxis: "x" })]);
  const [viewport, api] = useEmblaCarousel(
    { align: "start", containScroll: "keepSnaps", skipSnaps: false },
    plugins,
  );
  const [selected, setSelected] = useState(0);
  const [edges, setEdges] = useState({ prev: false, next: true });
  useEffect(() => {
    if (!api) return;
    const update = () => {
      setSelected(api.selectedScrollSnap());
      setEdges({ prev: api.canScrollPrev(), next: api.canScrollNext() });
    };
    update();
    api.on("select", update).on("reInit", update);
    return () => {
      api.off("select", update).off("reInit", update);
    };
  }, [api]);
  // 動きを減らす設定では、滑らせずに切り替える
  const prev = useCallback(() => api?.scrollPrev(reducedMotion()), [api]);
  const next = useCallback(() => api?.scrollNext(reducedMotion()), [api]);

  return (
    <section aria-labelledby="highlights" aria-roledescription="carousel">
      <div className="flex items-end justify-between gap-6">
        <h2
          id="highlights"
          className="text-3xl leading-tight font-bold tracking-tight md:text-4xl xl:text-5xl"
        >
          {t("highlights_heading")}
        </h2>
        <div className="flex shrink-0 gap-2">
          <button
            type="button"
            aria-label={t("highlights_prev")}
            disabled={!edges.prev}
            onClick={prev}
            className={buttonClass({ variant: "card" })}
          >
            <CaretLeftIcon className="size-5" weight="bold" />
          </button>
          <button
            type="button"
            aria-label={t("highlights_next")}
            disabled={!edges.next}
            onClick={next}
            className={buttonClass({ variant: "card" })}
          >
            <CaretRightIcon className="size-5" weight="bold" />
          </button>
        </div>
      </div>
      <div className="mt-10 md:mt-14">
        {/* ponytail: 絵はまだ仮なので読み上げない。絵を入れたら、それぞれに代わりの文を付けて読ませる */}
        <div ref={viewport} aria-hidden className="overflow-hidden rounded-(--radius-xl)">
          <ul className={`flex touch-pan-y ${gapOffset}`}>
            {Array.from({ length: SLIDES }, (_, i) => (
              <li key={i} className={`min-w-0 shrink-0 grow-0 ${slideWidth}`}>
                {/* 絵のプレースホルダー */}
                <div className="aspect-video rounded-(--radius-xl) bg-card" />
              </li>
            ))}
          </ul>
        </div>
        {/* 選んだスライドの説明。切り替わったら読み上げる。幅はスライドの並びと同じ組で測る */}
        <div aria-live="polite" className={gapOffset}>
          <div key={selected} className={`highlights-text ${slideWidth}`}>
            {/* アイコンと文章の大きさは信条の段落（ミッションなど）とそろえる */}
            <StarIcon
              aria-hidden
              weight="fill"
              viewBox="16 16 224 216"
              className={cx(decorIconClass, "mt-10 aspect-28/27 md:mt-12")}
            />
            <h3 className="mt-5 text-2xl leading-tight font-bold tracking-tight md:text-3xl">
              {t("highlight_title", { n: selected + 1 })}
            </h3>
            <p className="mt-4 text-base leading-8 text-pretty text-neutral-text-low md:text-lg md:leading-9">
              {t("highlight_body")}
            </p>
          </div>
        </div>
      </div>
    </section>
  );
}
