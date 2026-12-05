import { CaretLeftIcon, CaretRightIcon, StarIcon } from "@phosphor-icons/react";
import useEmblaCarousel from "embla-carousel-react";
import { WheelGesturesPlugin } from "embla-carousel-wheel-gestures";
import { type CSSProperties, useCallback, useEffect, useRef, useState } from "react";

import { useT } from "@/i18n/index";
import { reducedMotion } from "@/motion/reducedMotion";
import {
  buttonClass,
  cx,
  decorIconClass,
  sectionBodyClass,
  sectionHeadingClass,
} from "@/ui/variants";

// ponytail: 中身はまだ仮。機能が決まったら、スライドごとに絵、アイコン、文言のキーを持たせる
const SLIDES = 5;

/**
 * スライドの幅（列に対する割合）と、前のスライドとの隙間（左の余白）。隙間の分は並びを左へずらして打ち消し、端のスライドの
 * 絵を列の左右の端にそろえる（gapOffset）。下の説明も同じ組で置き、列の左端に止めたスライドと幅をそろえる。狭い画面では
 * 絵を列の幅いっぱいにし、次のスライドは隙間の先から画面の端までだけ見せる
 */
const slideWidth = "w-full pl-4 md:w-[90%] md:pl-8 lg:w-[75%]";
const gapOffset = "-ml-4 md:-ml-8";

/**
 * 機能ページの特徴のカルーセル。見出しの下に、特徴の絵（狭い画面では縦長の 4:5、md 以上では 16:9）を横に並べ、選んだものを列の左端に止める。説明が左に
 * そろうので、最後のスライドも右に空きを出して列の左端に止める（containScroll を切る）。スワイプ、ドラッグ、タッチパッドの横のスワイプは
 * Embla Carousel が受け持ち、スライドごとにぴったり止める（途中で止めず、飛ばさない）。列の外のスライドも画面の左右の端まで
 * 見せ、端は地の色へ溶かす（styles.css の .highlights-fade）。選んでいないスライドは薄くし、押すと選ぶ。アイコン、題名、説明は絵の下の左に
 * 1 組だけ置き、選んだスライドのものに替える。キーボードとマウスでは見出しの横の前後のボタンで動かす。主にタッチで操作する
 * 端末（pointer: coarse）では、見出しの横ではなく絵の並びの左右の端に重ねて出す
 */
export function Highlights() {
  const t = useT("features");
  // タッチパッドの横のスワイプ（ホイールの横の動き）でも、ドラッグと同じく動かして止める
  const [plugins] = useState(() => [WheelGesturesPlugin({ forceWheelAxis: "x" })]);
  const [viewport, api] = useEmblaCarousel(
    { align: "start", containScroll: false, skipSnaps: false },
    plugins,
  );
  const [selected, setSelected] = useState(0);
  // 抜けていく前の説明と、進んだ向き（次へ 1、前へ -1）
  const [leaving, setLeaving] = useState<{ i: number; dir: 1 | -1 } | null>(null);
  const [dir, setDir] = useState<1 | -1>(1);
  const last = useRef(0);
  const [edges, setEdges] = useState({ prev: false, next: true });
  useEffect(() => {
    if (!api) return;
    const update = () => {
      const i = api.selectedScrollSnap();
      if (i !== last.current) {
        const d = i > last.current ? 1 : -1;
        setLeaving({ i: last.current, dir: d });
        setDir(d);
        last.current = i;
      }
      setSelected(i);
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
  // ドラッグの終わりの押し上げは、Embla が押したことにしない
  const pick = (i: number) => api?.scrollTo(i, reducedMotion());
  // アイコンと文章の大きさは信条の段落（ミッションなど）とそろえる
  const description = (i: number) => (
    <>
      <StarIcon
        aria-hidden
        weight="fill"
        viewBox="16 16 224 216"
        className={cx(decorIconClass, "mt-10 aspect-28/27 md:mt-12")}
      />
      <h3 className="mt-5 text-2xl leading-tight font-bold tracking-tight md:text-3xl">
        {t("highlight_title", { n: i + 1 })}
      </h3>
      <p className={cx("mt-4", sectionBodyClass)}>{t("highlight_body")}</p>
    </>
  );

  return (
    <section aria-labelledby="highlights" aria-roledescription="carousel">
      <div className="flex items-end justify-between gap-6">
        <h2 id="highlights" className={sectionHeadingClass}>
          {t("highlights_heading")}
        </h2>
        <div className="flex shrink-0 gap-2 pointer-coarse:hidden">
          <button
            type="button"
            aria-label={t("highlights_prev")}
            disabled={!edges.prev}
            onClick={prev}
            className={buttonClass({ variant: "card", size: "iconXl" })}
          >
            <CaretLeftIcon className="size-5 md:size-6" weight="bold" />
          </button>
          <button
            type="button"
            aria-label={t("highlights_next")}
            disabled={!edges.next}
            onClick={next}
            className={buttonClass({ variant: "card", size: "iconXl" })}
          >
            <CaretRightIcon className="size-5 md:size-6" weight="bold" />
          </button>
        </div>
      </div>
      <div className="relative mt-10 md:mt-14">
        {/*
          並びは列の幅で止め、はみ出した分は画面の左右の端まで見せる。押せる所も端まで広がる。列は画面の中央にあるので、
          列の幅（%）と画面の幅（vw）の差の半分だけ左右に広げる
          ponytail: 絵はまだ仮なので読み上げない。絵を入れたら、それぞれに代わりの文を付けて読ませる
        */}
        {/* スライドは押せるが、ボタンの波紋は出さない */}
        <div
          aria-hidden
          data-no-ripple
          className="highlights-fade ml-[calc(50%-50vw)] w-screen overflow-hidden px-[calc(50vw-50%)]"
        >
          <div ref={viewport}>
            <ul className={`flex touch-pan-y ${gapOffset}`}>
              {Array.from({ length: SLIDES }, (_, i) => (
                <li key={i} className={`min-w-0 shrink-0 grow-0 ${slideWidth}`}>
                  {/* 絵のプレースホルダー。キーボードでは前後のボタンで選ぶので、フォーカスは受けない */}
                  <button
                    type="button"
                    tabIndex={-1}
                    aria-label={t("highlight_title", { n: i + 1 })}
                    onClick={() => pick(i)}
                    className={cx(
                      "block aspect-4/5 w-full rounded-(--radius-xl) bg-card transition-opacity duration-(--duration-slow) md:aspect-video",
                      // 選んでいないスライドは薄くして目立たせない
                      i !== selected && "cursor-pointer opacity-40 hover:opacity-60",
                    )}
                  />
                </li>
              ))}
            </ul>
          </div>
        </div>
        {/*
          主にタッチで操作する端末では、前後のボタンを絵の並びの左右の端（列の端）に重ねる。端まで来た向きのボタンは
          消し（フェード）、押せなくする（inert）
        */}
        {(["prev", "next"] as const).map((dir) => {
          const Icon = dir === "prev" ? CaretLeftIcon : CaretRightIcon;
          return (
            <div
              key={dir}
              inert={!edges[dir]}
              className={cx(
                "absolute top-1/2 hidden -translate-y-1/2 transition-opacity duration-(--duration-slow) pointer-coarse:block",
                dir === "prev" ? "left-0 -translate-x-1/2" : "right-0 translate-x-1/2",
                !edges[dir] && "opacity-0",
              )}
            >
              <button
                type="button"
                aria-label={t(dir === "prev" ? "highlights_prev" : "highlights_next")}
                onClick={dir === "prev" ? prev : next}
                // 絵の上でも紛れないように、浮いたパネル（panelClass）と同じ縁と影で浮かせる
                className={buttonClass({
                  variant: "card",
                  size: "iconXl",
                  className:
                    "border border-neutral-border-subtle shadow-[0_0_32px_var(--popup-shadow)]",
                })}
              >
                <Icon className="size-5 md:size-6" weight="bold" />
              </button>
            </div>
          );
        })}
      </div>
      {/*
        選んだスライドの説明。切り替わったら読み上げる。幅はスライドの並びと同じ組で測る。切り替えでは、前の説明を進んだ向きと
        逆へ抜き、新しい説明を進んだ向きから入れる（styles.css の .highlights-text）。2 つは同じ升に重ねる
      */}
      <div aria-live="polite" className={cx("grid", gapOffset)}>
        {leaving && (
          <div
            key={`out-${leaving.i}`}
            aria-hidden
            style={{ "--dir": leaving.dir } as CSSProperties}
            onAnimationEnd={() => setLeaving(null)}
            className={`highlights-text-out col-start-1 row-start-1 ${slideWidth}`}
          >
            {description(leaving.i)}
          </div>
        )}
        <div
          key={selected}
          style={{ "--dir": dir } as CSSProperties}
          className={`highlights-text col-start-1 row-start-1 ${slideWidth}`}
        >
          {description(selected)}
        </div>
      </div>
    </section>
  );
}
