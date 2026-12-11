import { CaretLeft } from "@phosphor-icons/react/dist/csr/CaretLeft";
import { CaretRight } from "@phosphor-icons/react/dist/csr/CaretRight";
import { useEffect, useRef, useState } from "react";

import { ThemedImage } from "@/docs/Shot";
import { useT } from "@/i18n/index";
import { reducedMotion } from "@/motion/reducedMotion";
import { cx } from "@/ui/variants";

type Slide = { name: string; label: string; alt: string; width: number; height: number };

// モバイルはタッチ操作（スワイプ）を前提にして、前後のボタンは sm 以上でだけ出す
const CARET =
  "hidden size-8 shrink-0 items-center justify-center rounded-full text-neutral-text hover:bg-panel sm:inline-flex";

/**
 * 並べた絵を横に切り替える、ドキュメントだけのカルーセル（`Shot` と同じカードに載せる）。絵はスワイプかスクロールで 1 枚ずつ送り
 * （スクロールのスナップ）、下の名前の帯でも選ぶ。sm 以上では、名前の帯の左右の端に前後のボタンを置く（モバイルには出さない）。
 * 前後のボタンは端でもう一方の端へ回る。名前の帯は折り返さず、幅に収まるときは中央に並べ、収まらないときは横へ動かせて、
 * 選んだ名前を中央へ寄せる。
 * 絵は、いちばん幅のある絵を枠いっぱいにした縮尺でそろえて見せる（種類によらず、実物の大きさの違いがそのまま見える）
 * `raised` は `Shot` と同じ（ダークテーマでもカードを黒にしない）
 */
export function ShotCarousel({
  slides,
  raised,
}: {
  slides: readonly Slide[];
  raised?: boolean;
}) {
  const t = useT("docs");
  const track = useRef<HTMLDivElement>(null);
  const strip = useRef<HTMLDivElement>(null);
  const frame = useRef(0);
  // ボタンで送っている間の行き先と、その確定を待つタイマー（送っている間は、途中の枚数でスクロールの位置から選びなおさない）
  const heading = useRef<number | null>(null);
  const arrive = useRef(0);
  const [index, setIndex] = useState(0);
  const widest = Math.max(...slides.map((slide) => slide.width));
  const smooth = () => (reducedMotion() ? "auto" : "smooth");

  useEffect(
    () => () => {
      cancelAnimationFrame(frame.current);
      clearTimeout(arrive.current);
    },
    [],
  );

  // 名前が帯に収まらないとき、選んだ名前を帯の中央へ寄せる
  // oxlint-disable-next-line react-hooks/exhaustive-deps -- smooth は ref を読まない関数で、描画ごとに作り直しても結果は同じ
  useEffect(() => {
    const el = strip.current;
    const label = el?.children[index] as HTMLElement | undefined;
    if (el && label)
      el.scrollTo({
        left: label.offsetLeft + label.offsetWidth / 2 - el.clientWidth / 2,
        behavior: smooth(),
      });
  }, [index]);

  // スクロールの位置から、見えている 1 枚を決める
  const follow = () => {
    cancelAnimationFrame(frame.current);
    frame.current = requestAnimationFrame(() => {
      const el = track.current;
      if (!el?.clientWidth) return;
      const at = Math.round(el.scrollLeft / el.clientWidth);
      // 送っている間は、着くまで行き先を選んだままにする（途中の枚数を通っても、選んだ名前の背景が消えない）
      if (heading.current === null) setIndex(at);
      else if (at === heading.current) heading.current = null;
    });
  };
  const go = (to: number) => {
    const el = track.current;
    const n = slides.length;
    const next = ((to % n) + n) % n;
    heading.current = next;
    setIndex(next);
    // 着いた合図が来ない場合（すでにそこにいる、動きを減らす設定など）に備えて、選びなおしを再開する
    clearTimeout(arrive.current);
    arrive.current = window.setTimeout(() => {
      if (heading.current === null) return;
      heading.current = null;
      follow();
    }, 800);
    el?.scrollTo({ left: next * el.clientWidth, behavior: smooth() });
  };

  return (
    <figure
      aria-roledescription="carousel"
      className={cx("my-6 rounded-(--radius-xl) bg-card p-4", !raised && "dark:bg-[black]")}
    >
      <div
        ref={track}
        // oxlint-disable-next-line jsx-a11y/no-noninteractive-tabindex -- 横に動かせる領域は、キーボードでも矢印キーで動かせるようにフォーカスを受ける
        tabIndex={0}
        onScroll={follow}
        className="flex snap-x snap-mandatory overflow-x-auto rounded-(--radius-md) [scrollbar-width:none] focus-visible:outline-2 focus-visible:outline-(--progress) [&::-webkit-scrollbar]:hidden"
      >
        {slides.map((slide) => (
          <div
            key={slide.name}
            // oxlint-disable-next-line jsx-a11y/prefer-tag-over-role -- カルーセルの 1 枚の標準の書き方（aria-roledescription="slide" を付けた group）
            role="group"
            aria-roledescription="slide"
            aria-label={slide.label}
            className="flex w-full shrink-0 snap-center snap-always items-center justify-center"
          >
            <div style={{ width: `${(slide.width / widest) * 100}%` }}>
              <ThemedImage {...slide} />
            </div>
          </div>
        ))}
      </div>
      <div className="mt-4 flex items-center justify-center gap-1">
        <button
          type="button"
          aria-label={t("carousel_previous")}
          onClick={() => go(index - 1)}
          className={CARET}
        >
          <CaretLeft weight="bold" />
        </button>
        <div
          ref={strip}
          // 帯はラベルの幅だけにして、前後のボタンをラベルのすぐ左右に付ける。収まらないときは、帯が幅いっぱいになって動かせる
          // offsetLeft が帯の左端を基準にするよう relative を付ける
          className="relative flex min-w-0 overflow-x-auto [scrollbar-width:none] [&::-webkit-scrollbar]:hidden"
        >
          {slides.map((slide, i) => (
            <button
              key={slide.name}
              type="button"
              aria-current={i === index}
              onClick={() => go(i)}
              className={cx(
                "mx-0.5 shrink-0 rounded-full px-3 py-1 text-sm font-medium whitespace-nowrap",
                i === index
                  ? // 本文のボタンの指定（ホバーの色と、色が 0.3 秒かけて変わる指定。styles.css の #nd-page）に負けず、選んだらすぐ選択の色にする
                    "bg-(--progress)! text-(--card)! transition-none!"
                  : "text-neutral-text hover:bg-panel",
              )}
            >
              {slide.label}
            </button>
          ))}
        </div>
        <button
          type="button"
          aria-label={t("carousel_next")}
          onClick={() => go(index + 1)}
          className={CARET}
        >
          <CaretRight weight="bold" />
        </button>
      </div>
    </figure>
  );
}
