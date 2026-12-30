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
import { glide } from "@/about/glide";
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
 * 特徴スライド定義。アイコンは段落装飾アイコン（`decorIconClass`）と同様に `viewBox` を形状の外枠へ合わせ、
 * 幅はそのアスペクト比（`aspect-*`）で決める。ビジュアル（`art`）は枠の中央に配置し、選択状態（`active`）で
 * アニメーションを切り替えられる
 */
type Slide = { icon: ReactNode; art?: (active: boolean) => ReactNode; title: string; body: string };

/**
 * ロケールが変わるまで同一配列を返す。スライドは選択状態が変わった項目のみ再描画し（`SlideItem`）、
 * 切り替えのたびに全ビジュアル（文字盤の画像等）を再描画しないようにする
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
        // ダッシュボードを開き、デスクトップ（KDE Plasma のスクリーンショット）をミラーリングする動画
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
        // デザイン・時刻・色が異なる手首の時計の文字盤をドット状に並べる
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
        // ミラーリング画面から画像やテキストをパネル外へドラッグして VR ゲームへ送信する動画
        art: (active) => <ForwardFilm active={active} />,
        title: t("highlight_forward_title"),
        body: t("highlight_forward_body"),
      },
      // プラグインの紹介には仮のアイコンを使う
      {
        icon: (
          <StarIcon
            aria-hidden
            weight="fill"
            viewBox="16 16 224 216"
            className={cx(decorIconClass, "aspect-28/27")}
          />
        ),
        title: t("highlight_plugins_title"),
        body: t("highlight_plugins_body"),
      },
    ];
  }, [locale]);
}

/**
 * スライド幅（カラムに対する割合）と前スライドとの間隔（左パディング）。間隔分はリストを左へオフセットして打ち消し、
 * 端のスライドのビジュアルをカラム左右端へ整列する（`gapOffset`）。下部の説明も同一のクラス構成で配置し、
 * カラム左端に停止したスライドと幅を合わせる。狭い画面ではビジュアルをカラム幅いっぱいにし、
 * 次スライドは間隔の先からカード端までのみ見せる
 */
const slideWidth = "w-full pl-4 md:w-[90%] md:pl-8 lg:w-[70%]";
const gapOffset = "-ml-4 md:-ml-8";

/**
 * ビジュアルのサイズ。アスペクト比は `md` 未満で 4:5、`md`〜`lg` は 1:1、`lg` 以上は 16:9 とする。
 * ただし見出し・ビジュアル・説明がフレーム内側（`--frame-height`）に収まるよう、高さはフレーム内側から見出し・説明および
 * 上下余白（合計24rem）を差し引いた値を上限とし、アスペクト比を横長側へ緩和する。上限は 2:1（スライド幅の50cqw）まで。
 * ponytail: ビジュアルを入れたら、変形した枠へ object-cover で合わせる
 */
const imageSize =
  "aspect-4/5 max-h-[calc(var(--frame-height)-24rem)] min-h-[50cqw] md:aspect-square lg:aspect-video";

type Dir = "prev" | "next";
const DIRS: readonly Dir[] = ["prev", "next"];
const CARETS = { prev: CaretLeftIcon, next: CaretRightIcon };
/** 説明の切り替え時に水平方向へ移動する量（px） */
const SHIFT = 64;

/** 選択状態が変わったときのみ再描画するスライド（ビジュアル枠）。キーボード操作は前後ボタンで行うためフォーカスは受けない */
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
 * About ページの特徴カルーセル。見出しの下に特徴ビジュアル（サイズは `imageSize`）を横並びに配置し、選択中のスライドを
 * カラム左端に停止させる。説明が左揃えになるため、最終スライドも右側に余白を設けてカラム左端に停止させる（`containScroll: false`）。
 * スワイプ・ドラッグ・タッチパッド横スワイプは Embla Carousel で処理し、スライド単位で確実にスナップさせる（途中停止やスキップなし）。
 * カラム外のスライドは本文カードの左右端まで表示してクリッピングし、端はカードの背景色へフェードさせる（`styles.css` の `.highlights-fade`）。
 * 非選択スライドは薄く表示し、クリックで選択できる。アイコン・タイトル・説明はビジュアル下部の左側に1セットだけ配置し、
 * 選択スライドの内容へ切り替える。前後ボタンはキーボード・マウス環境では見出しの横に、タッチ主体端末（`pointer: coarse`）では
 * スライド列の左右端に重ねて表示する。
 *
 * セクション全体を本文カード幅に広げ、水平方向のはみ出しをクリッピングする（`overflow-x: clip`）。切り替え時に横移動する説明や
 * 端に重ねたボタンがカード右外へ出るとページ幅が広がる。Android 版 Chrome では `body` に水平クリッピングがあっても、
 * その幅まで横スクロール可能になり横スクロールバーが一瞬表示されるため
 */
export function Highlights() {
  const t = useT("about");
  const slides = useSlides();
  // タッチパッドの横スワイプ（横ホイール入力）でも、ドラッグと同様に移動してスナップさせる
  const [plugins] = useState(() => [WheelGesturesPlugin({ forceWheelAxis: "x" })]);
  const [viewport, api] = useEmblaCarousel(
    { align: "start", containScroll: false, skipSnaps: false },
    plugins,
  );
  const [selected, setSelected] = useState(0);
  const [settled, setSettled] = useState<number | null>(0);
  // 退場中の説明インデックス一覧（アニメーション軽減設定時は空）と進行方向（次へ `1`、前へ `-1`）
  const [leaving, setLeaving] = useState<number[]>([]);
  const step = useRef<1 | -1>(1);
  const last = useRef(0);
  const [edges, setEdges] = useState({ prev: false, next: true });
  useEffect(() => (api ? glide(api) : undefined), [api]);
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
    // 完全停止までの微動が長いため、残距離がスライド幅の1%以内に入ったら再生を開始する。
    // 等間隔のスナップ位置と進捗のみを用い、移動中に DOM 計測は行わない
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
      // 再初期化したエンジンは前回のドラッグ状態を引き継がない（再初期化時は `pointerUp` が発火しないため）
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
    説明の切り替えアニメーション。前の説明が進行方向と逆側へ退場してから、新しい説明を進行方向側から入場させる
    （重ならないよう、入場は退場のデュレーション分だけ遅延させ、それまでは非表示とする）。退場した説明は非表示に戻す。
    初回表示とアニメーション軽減設定時はアニメーションしない。
    説明要素はスライド数分をあらかじめ配置し、退場中も入場中も同一要素を再利用して現在の不透明度と位置から継続する。
    連続切り替え時に非表示のままの説明が退場側へ回ることがあるが、要素を再生成すると不透明度が初期化されて一瞬見えるため再生成しない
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
    // 動かす間だけ独立したレイヤーにし、フレームごとの再描画を避ける（常に付けると、文字のアンチエイリアスが変わる）
    if (out) {
      out.style.willChange = "transform, opacity";
      anims.current.get(from)?.cancel();
      anims.current.set(
        from,
        animate(out, {
          opacity: 0,
          x: -shift,
          duration: outTime,
          ease: "in(2)",
          onComplete: () => {
            out.style.willChange = "";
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
    incoming.style.willChange = "transform, opacity";
    anims.current.set(
      selected,
      animate(incoming, {
        opacity: 1,
        x: 0,
        delay: visible ? 0 : outTime,
        duration: duration("slow"),
        ease: "out(2)",
        onComplete: () => {
          incoming.style.willChange = "";
        },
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
  // アイコンとテキストのサイズは信条セクションの段落（ミッション等）と統一する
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
          スライド列はカラム幅に揃えつつ、はみ出した分はカード左右端まで表示する（クリック可能範囲も端まで広げる）。
          カラムからカード端までの余白（`--corner-margin-x`）分だけ左右に拡張する。スライドは押下可能だがリップル効果は無効化する。
          ビジュアルは装飾であり、内容は下部の説明が読み上げるためスライド列自体は読み上げ対象外とする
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
          タッチ主体端末では、前後ボタンをスライド列の左右端（カラム端）に重ねて配置する。ビジュアル上でも視認できるよう、
          フローティングパネルと同じ枠線と影を付ける。端に達した方向のボタンはフェードアウトして操作不可にする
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
        選択中スライドの説明。切り替え時にスクリーンリーダーへ通知する。幅はスライド列と同一のクラス構成で揃える。
        切り替え時は前の説明を進行方向と逆側へ退場させ、新しい説明を進行方向側から入場させる。退場要素と入場要素は同じグリッドセルに重ね、
        入場要素を前面に配置する。非選択の説明も初期状態から非表示で配置しておく（高さ計算には含めない）。フォントは遅延読み込みされることがあり、
        初出の説明を切り替え時に動的追加するとレイアウト再構築が発生してアニメーションが引っかかるため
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
