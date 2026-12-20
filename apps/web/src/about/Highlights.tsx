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
import {
  memo,
  type ReactNode,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";

import { DesktopFilm } from "@/about/DesktopFilm";
import { ForwardFilm } from "@/about/ForwardFilm";
import { RustLogo } from "@/about/RustLogo";
import { WristDots } from "@/about/WristDots";
import { translate, useLocale, useT } from "@/i18n/index";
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
 * 決める。絵（art）は枠の中央に置き、選ばれているか（active）で動きを変えられる
 */
type Slide = { icon: ReactNode; art?: (active: boolean) => ReactNode; title: string; body: string };

/**
 * 言語が変わるまで同じ配列を返す。スライドは選ばれているかどうかが変わったものだけを描き直し（SlideItem）、入れ替えの
 * たびに全部の絵（文字盤の画像など）を描き直さない
 */
function useSlides(): Slide[] {
  const locale = useLocale();
  return useMemo<Slide[]>(() => {
    const t = (key: Parameters<typeof translate<"about">>[2], vars?: Record<string, number>) =>
      translate(locale, "about", key, vars);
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
  }, [locale]);
}

/**
 * スライドの幅（列に対する割合）と、前のスライドとの隙間（左の余白）。隙間の分は並びを左へずらして打ち消し、端のスライドの
 * 絵を列の左右の端にそろえる（gapOffset）。下の説明も同じ組で置き、列の左端に止めたスライドと幅をそろえる。狭い画面では
 * 絵を列の幅いっぱいにし、次のスライドは隙間の先からカードの端までだけ見せる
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

/** 選ばれているかどうかが変わったときだけ描き直すスライド（絵の枠）。キーボードでは前後のボタンで選ぶので、フォーカスは受けない */
const SlideItem = memo(function SlideItem({
  slide,
  index,
  active,
  play,
  onPick,
}: {
  slide: Slide;
  index: number;
  active: boolean;
  play: boolean;
  onPick: (i: number) => void;
}) {
  return (
    <li className={`@container min-w-0 shrink-0 grow-0 ${slideWidth}`}>
      <button
        type="button"
        tabIndex={-1}
        aria-label={slide.title}
        onClick={() => onPick(index)}
        className={cx(
          "relative flex w-full items-center justify-center rounded-(--radius-xl) bg-card text-neutral-text transition-opacity duration-(--duration-slow)",
          imageSize,
          // 選んでいないスライドは薄くして目立たせない
          !active && "cursor-pointer opacity-40 hover:opacity-60",
        )}
      >
        {slide.art?.(play)}
      </button>
    </li>
  );
});

/**
 * About ページの特徴のカルーセル。見出しの下に、特徴の絵（大きさは imageSize）を横に並べ、選んだものを
 * 列の左端に止める。説明が左にそろうので、最後のスライドも右に空きを出して列の左端に止める（containScroll を切る）。
 * スワイプ、ドラッグ、タッチパッドの横のスワイプは Embla Carousel が受け持ち、スライドごとにぴったり止める（途中で止めず、
 * 飛ばさない）。列の外のスライドは本文のカードの左右の端まで見せて切り、端はカードの地の色へ溶かす（styles.css の .highlights-fade）。選んでいない
 * スライドは薄くし、押すと選ぶ。アイコン、題名、説明は絵の下の左に 1 組だけ置き、選んだスライドのものに替える。前後のボタンは、
 * キーボードとマウスでは見出しの横に、主にタッチで操作する端末（pointer: coarse）では絵の並びの左右の端に重ねて出す。
 *
 * 全体を本文のカードの幅に広げ、横にはみ出した分を切る（overflow-x: clip）。入れ替えで横へ動く説明や、端に重ねたボタンがカードの
 * 右の外へ出ると、ページが横に広がる。Android の Chrome は、body が横を切っていても、その幅まで画面を横に動かせるように
 * して、横のスクロールバーを一瞬出す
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
  const [settled, setSettled] = useState<number | null>(0);
  // 抜けていく途中の説明（動きを減らす設定では出さない）と、進んだ向き（次へ 1、前へ -1）
  const [leaving, setLeaving] = useState<number[]>([]);
  const step = useRef<1 | -1>(1);
  const last = useRef(0);
  const [edges, setEdges] = useState({ prev: false, next: true });
  useEffect(() => {
    if (!api) return;
    let pending = false;
    // ドラッグ中は、指を離すまで選んだスライドが変わらないので、通り過ぎるスライドを止まったことにしない
    let dragging = false;
    const update = () => {
      const i = api.selectedScrollSnap();
      if (i !== last.current) {
        pending = !reducedMotion();
        setSettled(pending ? null : i);
        step.current = i > last.current ? 1 : -1;
        const from = last.current;
        setLeaving((l) =>
          reducedMotion() ? [] : [...l.filter((n) => n !== i && n !== from), from],
        );
        last.current = i;
      }
      setSelected(i);
      const prev = api.canScrollPrev();
      const next = api.canScrollNext();
      setEdges((e) => (e.prev === prev && e.next === next ? e : { prev, next }));
    };
    const settle = () => {
      pending = false;
      setSettled(api.selectedScrollSnap());
    };
    // 完全停止までの微動は長いので、残りがスライド幅の 1% に入ったら再生する。
    // 等間隔のスナップ位置と進捗だけを使い、移動中に DOM を測らない。
    const scroll = () => {
      if (!pending || dragging) return;
      const snaps = api.scrollSnapList();
      const distance = Math.abs(api.scrollProgress() - snaps[api.selectedScrollSnap()]);
      if (distance <= (snaps[1] - snaps[0]) * 0.01) settle();
    };
    const press = () => {
      dragging = true;
    };
    const release = () => {
      dragging = false;
    };
    const reset = () => {
      // 作り直したエンジンは前のドラッグを引き継がない（作り直しでは pointerUp が来ない）
      dragging = false;
      update();
      settle();
    };
    reset();
    api
      .on("select", update)
      .on("reInit", reset)
      .on("settle", settle)
      .on("scroll", scroll)
      .on("pointerDown", press)
      .on("pointerUp", release);
    return () => {
      api
        .off("select", update)
        .off("reInit", reset)
        .off("settle", settle)
        .off("scroll", scroll)
        .off("pointerDown", press)
        .off("pointerUp", release);
    };
  }, [api]);

  /*
    説明の入れ替え。前の説明が進んだ向きと逆の側へ抜けて消えてから、新しい説明が進んだ向きの側から入る（重ならないように、
    入りは抜けの長さだけ遅らせ、それまでは隠す）。抜けた説明は消す。最初の表示と、動きを減らす設定では動かさない。
    説明はスライドの数だけ最初から置いておき、抜ける間も入る間も同じ要素を使い続け、動きは今の濃さと位置から続ける。続けて
    入れ替えると、まだ隠れたままの説明が抜ける側に回るが、要素を作り直すと濃さが戻って一瞬見えるので、作り直さない
  */
  const nodes = useRef(new Map<number, HTMLDivElement>());
  const anims = useRef(new Map<number, { cancel: () => void }>());
  const shown = useRef(selected);
  useLayoutEffect(() => {
    const from = shown.current;
    shown.current = selected;
    if (from === selected) return;
    if (reducedMotion()) {
      // 動きの途中で設定が変わっても、前の説明を消して選んだ説明を出す
      for (const i of [from, selected]) anims.current.get(i)?.cancel();
      const out = nodes.current.get(from);
      const incoming = nodes.current.get(selected);
      if (out) utils.set(out, { opacity: 0, x: 0 });
      if (incoming) utils.set(incoming, { opacity: 1, x: 0 });
      return;
    }
    const shift = step.current * SHIFT;
    const outTime = duration("normal");
    const out = nodes.current.get(from);
    if (out) {
      anims.current.get(from)?.cancel();
      anims.current.set(
        from,
        animate(out, {
          opacity: 0,
          x: -shift,
          duration: outTime,
          ease: "in(2)",
          onComplete: () => {
            anims.current.delete(from);
            setLeaving((l) => l.filter((n) => n !== from));
          },
        }),
      );
    }
    const incoming = nodes.current.get(selected);
    if (!incoming) return;
    anims.current.get(selected)?.cancel();
    // 抜けている途中で戻ってきた説明は、見えている濃さと位置からそのまま戻す。隠れていた説明は進んだ向きの側から入れる
    const visible = Number(incoming.style.opacity || 0) > 0;
    if (!visible) utils.set(incoming, { opacity: 0, x: shift });
    anims.current.set(
      selected,
      animate(incoming, {
        opacity: 1,
        x: 0,
        delay: visible ? 0 : outTime,
        duration: duration("slow"),
        ease: "out(2)",
      }),
    );
  }, [selected]);
  useEffect(() => {
    const running = anims.current;
    return () => running.forEach((a) => a.cancel());
  }, []);

  // 動きを減らす設定では、滑らせずに切り替える。ドラッグの終わりの押し上げは、Embla が押したことにしない
  const go = (dir: Dir) =>
    dir === "prev" ? api?.scrollPrev(reducedMotion()) : api?.scrollNext(reducedMotion());
  const pick = useCallback((i: number) => api?.scrollTo(i, reducedMotion()), [api]);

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
    <section
      aria-labelledby="highlights"
      aria-roledescription="carousel"
      className="-mx-(--corner-margin-x) overflow-x-clip px-(--corner-margin-x)"
    >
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
          並びは列の幅で止め、はみ出した分はカードの左右の端まで見せる。押せる所も端まで広がる。列からカードの端までの余白（--corner-margin-x）の分だけ
          左右に広げる。スライドは押せるが、ボタンの波紋は出さない。絵は飾りで、
          中身は下の説明が読み上げるので、並びは読み上げない
        */}
        <div
          aria-hidden
          data-no-ripple
          className="highlights-fade -mx-(--corner-margin-x) overflow-hidden px-(--corner-margin-x)"
        >
          <div ref={viewport}>
            <ul className={`flex touch-pan-y ${gapOffset}`}>
              {slides.map((slide, i) => (
                <SlideItem
                  key={i}
                  slide={slide}
                  index={i}
                  active={i === selected}
                  play={i === selected && i === settled}
                  onPick={pick}
                />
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
        逆へ抜き、新しい説明を進んだ向きから入れる。抜けていくものと入ってくるものは同じ升に重ね、入ってくるものを上に置く。
        選んでいない説明も最初から隠して置く（高さには数えない）。書体は後から読み込まれることがあり、初めて出す
        説明を入れ替えのたびに足すと、その場で組み直しが起きて動きが止まる
      */}
      <div aria-live="polite" className={cx("relative grid", gapOffset)}>
        {slides.map((_, i) => (
          <div
            key={i}
            ref={(el) => {
              if (el) nodes.current.set(i, el);
              else nodes.current.delete(i);
            }}
            aria-hidden={i !== selected || undefined}
            className={cx(
              `col-start-1 row-start-1 ${slideWidth}`,
              i === selected ? "z-10" : "pointer-events-none",
              i !== selected && !leaving.includes(i) && "invisible absolute top-0 left-0 opacity-0",
            )}
          >
            {description(i)}
          </div>
        ))}
      </div>
    </section>
  );
}
