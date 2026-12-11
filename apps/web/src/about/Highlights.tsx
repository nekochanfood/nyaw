import { CaretLeftIcon } from "@phosphor-icons/react/dist/csr/CaretLeft";
import { CaretRightIcon } from "@phosphor-icons/react/dist/csr/CaretRight";
import { CodeIcon } from "@phosphor-icons/react/dist/csr/Code";
import { DesktopIcon } from "@phosphor-icons/react/dist/csr/Desktop";
import { PaperPlaneTiltIcon } from "@phosphor-icons/react/dist/csr/PaperPlaneTilt";
import { StarIcon } from "@phosphor-icons/react/dist/csr/Star";
import { WatchIcon } from "@phosphor-icons/react/dist/csr/Watch";
import { animate, utils } from "animejs";
import useEmblaCarousel from "embla-carousel-react";
import { WheelGesturesPlugin } from "embla-carousel-wheel-gestures";
import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";

import { DesktopFilm } from "@/about/DesktopFilm";
import { ForwardFilm } from "@/about/ForwardFilm";
import { RustLogo } from "@/about/RustLogo";
import { WristDots } from "@/about/WristDots";
import { useT } from "@/i18n/index";
import { duration } from "@/motion/duration";
import { reducedMotion } from "@/motion/reducedMotion";
import {
  buttonClass,
  cx,
  decorIconClass,
  floatingClass,
  sectionBodyClass,
  sectionHeadingClass,
} from "@/ui/variants";

/**
 * 特徴。アイコンは段落の飾りのアイコン（decorIconClass）と同じく、viewBox を形の外枠に合わせ、幅はその縦横比（aspect-*）で
 * 決める。絵（art）は枠の中央に置き、選ばれているか（active）で動きを変えられる。枠の地はダークでは黒にする（文字盤やバーの地がカードの色と同じで、紛れるので）
 */
type Slide = { icon: ReactNode; art?: (active: boolean) => ReactNode; title: string; body: string };

function useSlides(): Slide[] {
  const t = useT("about");
  return [
    {
      icon: (
        <CodeIcon
          aria-hidden
          weight="fill"
          viewBox="24 40 208 176"
          className={cx(decorIconClass, "aspect-13/11")}
        />
      ),
      art: () => <RustLogo className="h-2/5 w-auto" />,
      title: t("highlight_rust_title"),
      body: t("highlight_rust_body"),
    },
    {
      icon: (
        <DesktopIcon
          aria-hidden
          weight="fill"
          viewBox="24 40 208 192"
          className={cx(decorIconClass, "aspect-13/12")}
        />
      ),
      // ダッシュボードを開き、デスクトップ（KDE Plasma のスクリーンショット）を映す動き
      art: (active) => <DesktopFilm active={active} />,
      title: t("highlight_desktop_title"),
      body: t("highlight_desktop_body"),
    },
    {
      icon: (
        <WatchIcon
          aria-hidden
          weight="fill"
          viewBox="48 16 160 224"
          className={cx(decorIconClass, "aspect-5/7")}
        />
      ),
      // デザイン、時刻、色の違う wrist の文字盤を水玉のように並べる
      art: () => <WristDots />,
      title: t("highlight_wrist_title"),
      body: t("highlight_wrist_body"),
    },
    {
      icon: (
        <PaperPlaneTiltIcon
          aria-hidden
          weight="fill"
          viewBox="8 24 224 224"
          className={cx(decorIconClass, "aspect-square")}
        />
      ),
      // 映した画面から画像や文字をパネルの外へドラッグして VR ゲームへ送る動き
      art: (active) => <ForwardFilm active={active} />,
      title: t("highlight_forward_title"),
      body: t("highlight_forward_body"),
    },
    // ponytail: 残りはまだ仮。機能が決まったら、ここに足す
    {
      icon: (
        <StarIcon
          aria-hidden
          weight="fill"
          viewBox="16 16 224 216"
          className={cx(decorIconClass, "aspect-28/27")}
        />
      ),
      title: t("highlight_title", { n: 5 }),
      body: t("highlight_body"),
    },
  ];
}

/**
 * スライドの幅（列に対する割合）と、前のスライドとの隙間（左の余白）。隙間の分は並びを左へずらして打ち消し、端のスライドの
 * 絵を列の左右の端にそろえる（gapOffset）。下の説明も同じ組で置き、列の左端に止めたスライドと幅をそろえる。狭い画面では
 * 絵を列の幅いっぱいにし、次のスライドは隙間の先から画面の端までだけ見せる
 */
const slideWidth = "w-full pl-4 md:w-[90%] md:pl-8 lg:w-[70%]";
const gapOffset = "-ml-4 md:-ml-8";

/**
 * 絵の大きさ。縦横比は md 未満で縦長の 4:5、md から lg までは 1:1、lg 以上は 16:9 にする。ただし、見出し、絵、説明が帯の内側
 * （--frame-height）に収まるように、高さは帯の内側から見出しと説明の分と、上下の空き（合わせて 24rem）を引いた
 * 高さまでにし、縦横比のほうを横長へ崩す。崩すのは 2:1（スライドの幅の 50cqw）まで
 * ponytail: 絵を入れたら、崩れた枠に object-cover で合わせる
 */
const imageSize =
  "aspect-4/5 max-h-[calc(var(--frame-height)-24rem)] min-h-[50cqw] md:aspect-square lg:aspect-video";

type Dir = "prev" | "next";
const DIRS: readonly Dir[] = ["prev", "next"];
const CARETS = { prev: CaretLeftIcon, next: CaretRightIcon };
/** 説明を入れ替えるときに横へ動かす量（px） */
const SHIFT = 64;

/**
 * About ページの特徴のカルーセル。見出しの下に、特徴の絵（大きさは imageSize）を横に並べ、選んだものを
 * 列の左端に止める。説明が左にそろうので、最後のスライドも右に空きを出して列の左端に止める（containScroll を切る）。
 * スワイプ、ドラッグ、タッチパッドの横のスワイプは Embla Carousel が受け持ち、スライドごとにぴったり止める（途中で止めず、
 * 飛ばさない）。列の外のスライドも画面の左右の端まで見せ、端は地の色へ溶かす（styles.css の .highlights-fade）。選んでいない
 * スライドは薄くし、押すと選ぶ。アイコン、題名、説明は絵の下の左に 1 組だけ置き、選んだスライドのものに替える。前後のボタンは、
 * キーボードとマウスでは見出しの横に、主にタッチで操作する端末（pointer: coarse）では絵の並びの左右の端に重ねて出す
 */
export function Highlights() {
  const t = useT("about");
  const slides = useSlides();
  // タッチパッドの横のスワイプ（ホイールの横の動き）でも、ドラッグと同じく動かして止める
  const [plugins] = useState(() => [WheelGesturesPlugin({ forceWheelAxis: "x" })]);
  const [viewport, api] = useEmblaCarousel(
    { align: "start", containScroll: false, skipSnaps: false },
    plugins,
  );
  const [selected, setSelected] = useState(0);
  // 抜けていく前の説明（動きを減らす設定では出さない）と、進んだ向き（次へ 1、前へ -1）
  const [leaving, setLeaving] = useState<number | null>(null);
  const step = useRef<1 | -1>(1);
  const last = useRef(0);
  const [edges, setEdges] = useState({ prev: false, next: true });
  useEffect(() => {
    if (!api) return;
    const update = () => {
      const i = api.selectedScrollSnap();
      if (i !== last.current) {
        step.current = i > last.current ? 1 : -1;
        setLeaving(reducedMotion() ? null : last.current);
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

  // 説明の入れ替え。前の説明が進んだ向きと逆の側へ抜けて消えてから、新しい説明が進んだ向きの側から入る（重ならないように、
  // 入りは抜けの長さだけ遅らせ、それまでは隠す）。抜けた説明は消す。最初の表示と、動きを減らす設定では動かさない
  const outRef = useRef<HTMLDivElement>(null);
  const inRef = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const out = outRef.current;
    const incoming = inRef.current;
    if (!out || !incoming) return;
    const shift = step.current * SHIFT;
    const outTime = duration("normal");
    const anims = [
      animate(out, {
        opacity: 0,
        x: -shift,
        duration: outTime,
        ease: "in(2)",
        onComplete: () => setLeaving(null),
      }),
      utils.set(incoming, { opacity: 0, x: shift }),
      animate(incoming, {
        opacity: 1,
        x: 0,
        delay: outTime,
        duration: duration("slow"),
        ease: "out(2)",
      }),
    ];
    return () => anims.forEach((a) => a.cancel());
  }, [selected]);
  // 動きを減らす設定では、滑らせずに切り替える。ドラッグの終わりの押し上げは、Embla が押したことにしない
  const go = (dir: Dir) =>
    dir === "prev" ? api?.scrollPrev(reducedMotion()) : api?.scrollNext(reducedMotion());
  const pick = (i: number) => api?.scrollTo(i, reducedMotion());

  const caret = (dir: Dir, { disabled, className }: { disabled?: boolean; className?: string }) => {
    const Icon = CARETS[dir];
    return (
      <button
        key={dir}
        type="button"
        disabled={disabled}
        aria-label={t(dir === "prev" ? "highlights_prev" : "highlights_next")}
        onClick={() => go(dir)}
        className={buttonClass({ variant: "card", size: "iconXl", className })}
      >
        <Icon className="size-5 md:size-6" weight="bold" />
      </button>
    );
  };
  // アイコンと文章の大きさは信条の段落（ミッションなど）とそろえる
  const description = (i: number) => (
    <>
      <div className="mt-10 md:mt-12">{slides[i].icon}</div>
      <h3 className="mt-5 text-2xl leading-tight font-bold tracking-tight md:text-3xl">
        {slides[i].title}
      </h3>
      <p className={cx("mt-4", sectionBodyClass)}>{slides[i].body}</p>
    </>
  );

  return (
    <section aria-labelledby="highlights" aria-roledescription="carousel">
      <div className="flex items-end justify-between gap-6">
        <h2 id="highlights" className={sectionHeadingClass}>
          {t("highlights_heading")}
        </h2>
        <div className="flex shrink-0 gap-2 pointer-coarse:hidden">
          {DIRS.map((dir) => caret(dir, { disabled: !edges[dir] }))}
        </div>
      </div>
      <div className="relative mt-10 md:mt-14">
        {/*
          並びは列の幅で止め、はみ出した分は画面の左右の端まで見せる。押せる所も端まで広がる。列は画面の中央にあるので、
          列の幅（%）と画面の幅（vw）の差の半分だけ左右に広げる。スライドは押せるが、ボタンの波紋は出さない。絵は飾りで、
          中身は下の説明が読み上げるので、並びは読み上げない
        */}
        <div
          aria-hidden
          data-no-ripple
          className="highlights-fade ml-[calc(50%-50vw)] w-screen overflow-hidden px-[calc(50vw-50%)]"
        >
          <div ref={viewport}>
            <ul className={`flex touch-pan-y ${gapOffset}`}>
              {slides.map((slide, i) => (
                <li key={i} className={`@container min-w-0 shrink-0 grow-0 ${slideWidth}`}>
                  {/* キーボードでは前後のボタンで選ぶので、フォーカスは受けない */}
                  <button
                    type="button"
                    tabIndex={-1}
                    aria-label={slide.title}
                    onClick={() => pick(i)}
                    className={cx(
                      "relative flex w-full items-center justify-center rounded-(--radius-xl) bg-card text-neutral-text transition-opacity dark:bg-[black] duration-(--duration-slow)",
                      imageSize,
                      // 選んでいないスライドは薄くして目立たせない
                      i !== selected && "cursor-pointer opacity-40 hover:opacity-60",
                    )}
                  >
                    {slide.art?.(i === selected)}
                  </button>
                </li>
              ))}
            </ul>
          </div>
        </div>
        {/*
          主にタッチで操作する端末では、前後のボタンを絵の並びの左右の端（列の端）に重ねる。絵の上でも紛れないように、
          浮いたパネルと同じ縁と影で浮かせる。端まで来た向きのボタンは消し（フェード）、押せなくする
        */}
        {DIRS.map((dir) => (
          <div
            key={dir}
            inert={!edges[dir]}
            className={cx(
              "absolute top-1/2 hidden -translate-y-1/2 transition-opacity duration-(--duration-slow) pointer-coarse:block",
              dir === "prev" ? "left-0 -translate-x-1/2" : "right-0 translate-x-1/2",
              !edges[dir] && "opacity-0",
            )}
          >
            {caret(dir, { className: floatingClass })}
          </div>
        ))}
      </div>
      {/*
        選んだスライドの説明。切り替わったら読み上げる。幅はスライドの並びと同じ組で測る。切り替えでは、前の説明を進んだ向きと
        逆へ抜き、新しい説明を進んだ向きから入れる。2 つは同じ升に重ねる
      */}
      <div aria-live="polite" className={cx("grid", gapOffset)}>
        {leaving !== null && (
          <div
            key={`out-${leaving}`}
            ref={outRef}
            aria-hidden
            className={`pointer-events-none col-start-1 row-start-1 ${slideWidth}`}
          >
            {description(leaving)}
          </div>
        )}
        <div ref={inRef} key={selected} className={`col-start-1 row-start-1 ${slideWidth}`}>
          {description(selected)}
        </div>
      </div>
    </section>
  );
}
