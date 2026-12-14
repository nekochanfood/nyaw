import { useRouterState } from "@tanstack/react-router";
import { type CSSProperties, type Ref, type RefObject, useLayoutEffect, useRef } from "react";

import { BUBBLES, CENTER, fromCenter, INTRO_ORDER, TALL_BUBBLES } from "@/bubbles/circles";
import { useBubbleInteraction } from "@/bubbles/interaction";
import { leaveBubbles } from "@/bubbles/intro";
import { cx } from "@/ui/variants";

// 灰色を 2 段階の濃さで透かす。ライトのカードの上では、ロゴの地の円（Latte の Crust と Mantle）とほぼ同じ色になる
const TONES = { strong: 20, soft: 10 } as const;

/** 丸を出すページ（ランディングページ）にいるか */
export const useBubblesPage = () =>
  useRouterState({ select: (s) => s.matches.some((m) => m.routeId === "/$locale/") });

/**
 * 丸を並べて描くだけの部品。親いっぱいに広がる。並べ方と動かし方は bubbles.css。`settled` は、イントロを済ませた並びで
 * 置く（ページの丸のイントロの状態に従わない）
 */
export function BubbleField({
  ref,
  masked,
  settled,
}: {
  ref?: Ref<HTMLDivElement>;
  masked?: boolean;
  settled?: boolean;
}) {
  return (
    <div
      ref={ref}
      aria-hidden
      className={cx("bubbles", masked && "brand-mask", settled && "bubbles-settled")}
    >
      <div
        className="bubble-layer absolute inset-0"
        style={{ "--last-order": BUBBLES.length - 1 } as CSSProperties}
      >
        {BUBBLES.map((bubble, i) => (
          <Bubble
            key={`${bubble[0]},${bubble[1]}`}
            at={bubble}
            order={INTRO_ORDER[i]}
            wideOnly={!bubble[4]}
          />
        ))}
        {/* 画面の外から回って入る丸なので、入る順番は最後の丸にそろえ、イントロを延ばさない */}
        {TALL_BUBBLES.map((bubble) => (
          <Bubble
            key={`${bubble[0]},${bubble[1]}`}
            at={bubble}
            order={BUBBLES.length - 1}
            tallOnly
          />
        ))}
      </div>
    </div>
  );
}

function Bubble({
  at,
  order,
  wideOnly,
  tallOnly,
}: {
  at: readonly [x: number, y: number, r: number, tone: keyof typeof TONES, ...unknown[]];
  order: number;
  wideOnly?: boolean;
  tallOnly?: boolean;
}) {
  const [x, y, r, tone] = at;
  // 中央から丸へ向かう向き（--dx, --dy）。イントロでは、この向きへカードの外まで離れた位置から集まる
  const length = fromCenter(at);
  return (
    <span
      className="bubble absolute rounded-full"
      data-wide-only={wideOnly ? "" : undefined}
      data-tall-only={tallOnly ? "" : undefined}
      style={
        {
          "--x": x - CENTER.x,
          "--y": y - CENTER.y,
          "--r": r,
          "--dx": (x - CENTER.x) / length,
          "--dy": (y - CENTER.y) / length,
          "--order": order,
          background: `color-mix(in srgb, var(--neutral-border) ${TONES[tone]}%, transparent)`,
        } as CSSProperties
      }
    />
  );
}

/**
 * ランディングページの本文の後ろの背景の効果。ロゴの地の円をもとにした丸が、全体でゆっくり回り続け、ポインターと
 * クリックに応える。本文のカードと一緒にスクロールする。丸ごとに速さや大きさを変えると奥行きの差（視差）に見える
 * ので、どの丸も同じように動かす。ロゴのイントロに合わせて、カードの外から集まってくる（丸のイントロ。intro.ts の
 * enterBubbles で始める）。動きを減らす設定では、最初から置いて止める。
 *
 * 親（SiteLayout の本文のカード）いっぱいに広がって中身の後ろに描くので、親に `relative isolate` を付ける。
 * ページの中身（PageTransition）はロゴの再生が終わるまで透明なので、その外に置く
 */
export function Bubbles() {
  const ref = useRef<HTMLDivElement>(null);
  useBubbleInteraction(ref);
  useResetOnLeave(ref);
  // 地の色の塗り替えでブランドの色になった側にだけ見せる（layout/brandWipe.ts）
  return <BubbleField ref={ref} masked />;
}

/**
 * 丸（ref）が外れたら、次に置いたときにイントロからやり直す（About ページのパネルへ引き継ぐときは除く。intro.ts の
 * leaveBubbles）。開発時の StrictMode は外さずに後始末だけを呼ぶので、実際に外れたことを確かめる
 */
export function useResetOnLeave(ref: RefObject<HTMLElement | null>) {
  useLayoutEffect(() => {
    const el = ref.current;
    return () =>
      queueMicrotask(() => {
        if (!el?.isConnected) leaveBubbles();
      });
  }, [ref]);
}

/**
 * 読み込み画面に描く丸。ページの丸は読み込み画面の下になるので、ランディングページではここにも本文のカードと同じ
 * 位置と大きさ（とブランドのテーマ）で描き、カードの外まで見せる。同じ CSS で同時に動くので、位置はそろう。読み込み画面
 * （layout/Loading.tsx）が、本文のカードの形に切り抜いてから、ページの丸と入れ替える
 */
export function LoadingBubbles() {
  const show = useBubblesPage();
  if (!show) return null;
  return (
    <div
      aria-hidden
      data-loading-bubbles
      data-brand
      className="brand-mask pointer-events-none absolute inset-0 overflow-hidden"
    >
      <div className="frame-x absolute inset-x-0 top-(--frame-top) h-(--frame-height)">
        <BubbleField />
      </div>
    </div>
  );
}
