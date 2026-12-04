import { CaretLeftIcon, CaretRightIcon, StarIcon } from "@phosphor-icons/react";
import useEmblaCarousel from "embla-carousel-react";
import { WheelGesturesPlugin } from "embla-carousel-wheel-gestures";
import { useCallback, useEffect, useState } from "react";

import { useT } from "@/i18n/index";
import { reducedMotion } from "@/motion/reducedMotion";
import { buttonClass } from "@/ui/variants";

// ponytail: 中身はまだ仮。機能が決まったら、スライドごとに絵、アイコン、文言のキーを持たせる
const SLIDES = 5;

/**
 * 機能ページの特徴のカルーセル。見出しの下に、絵（3:2）、アイコン、題名、説明のスライドを横に並べる。スワイプ、ドラッグ、
 * タッチパッドの横のスワイプは Embla Carousel が受け持ち、スライドごとにぴったり止める（途中で止めず、飛ばさない）。幅に余裕があれば、スライドの列は
 * 見出しより一段右から始める。列は帯の右端まで伸ばし、次のスライドを覗かせて、両端を地の色へ溶かす（styles.css の
 * .highlights-fade）。キーボードでは見出しの横の前後のボタンで動かす
 */
export function Highlights() {
  const t = useT("features");
  // タッチパッドの横のスワイプ（ホイールの横の動き）でも、ドラッグと同じく動かして止める
  const [plugins] = useState(() => [WheelGesturesPlugin({ forceWheelAxis: "x" })]);
  const [viewport, api] = useEmblaCarousel(
    { align: "start", containScroll: false, skipSnaps: false },
    plugins,
  );
  const [edges, setEdges] = useState({ prev: false, next: true });
  useEffect(() => {
    if (!api) return;
    const update = () => setEdges({ prev: api.canScrollPrev(), next: api.canScrollNext() });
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
      {/* 帯の右端まで伸ばす（説明の左右の余白の分だけはみ出す） */}
      <div
        ref={viewport}
        className="highlights-fade -mr-(--corner-margin-x) mt-10 overflow-hidden pl-(--highlights-indent) md:mt-14"
      >
        <ul className="flex touch-pan-y">
          {Array.from({ length: SLIDES }, (_, i) => (
            <li
              key={i}
              className="min-w-0 shrink-0 grow-0 basis-[85%] pr-6 md:basis-[62%] md:pr-8 lg:basis-[56%]"
            >
              {/* 絵のプレースホルダー */}
              <div className="aspect-3/2 rounded-(--radius-xl) bg-card" />
              <StarIcon aria-hidden weight="fill" className="mt-6 size-8 text-neutral-text-low" />
              <h3 className="mt-3 text-xl font-bold md:text-2xl">{t("highlight_title")}</h3>
              <p className="mt-3 text-base leading-8 text-pretty text-neutral-text-low md:text-lg md:leading-9">
                {t("highlight_body")}
              </p>
            </li>
          ))}
        </ul>
      </div>
    </section>
  );
}
