import { useRouterState } from "@tanstack/react-router";
import { type CSSProperties, type Ref, type RefObject, useLayoutEffect, useRef } from "react";

import { BUBBLES, CENTER, fromCenter, INTRO_ORDER, TALL_BUBBLES } from "@/bubbles/circles";
import { useBubbleInteraction } from "@/bubbles/interaction";
import { leaveBubbles } from "@/bubbles/intro";
import { cx } from "@/ui/variants";

// 灰色を2段階の不透明度で透過する。ライトテーマのカード上ではロゴ背景の円（Latte の Crust と Mantle）とほぼ同じ色になる
const TONES = { strong: 20, soft: 10 } as const;

/** 背景の円を表示するページ（ランディングページ）かどうかを返す */
export const useBubblesPage = () =>
  useRouterState({ select: (s) => s.matches.some((m) => m.routeId === "/$locale/") });

/**
 * 円を配置・描画するコンポーネント。親要素いっぱいに広がる。レイアウトとアニメーションは `bubbles.css` で定義する。
 * `settled` を指定するとイントロ完了状態の配置にする（ページ全体のイントロ状態に従わない）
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
        {/* 画面外から回転して入る円のため、入場順序を最後の円へ揃えてイントロ全体の時間を延ばさない */}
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
  // 中央から円へ向かう単位ベクトル（`--dx`, `--dy`）。イントロ時はこの方向へカード外まで離れた位置から集まる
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
 * ランディングページ本文背後の背景エフェクト。ロゴ背景の円をもとにした円群が全体で低速回転し続け、
 * ポインターとクリックに反応する。本文カードと一緒にスクロールする。円ごとに速度や倍率を変えると視差に見えるため、
 * すべての円を同じ挙動で動かす。ロゴのイントロに合わせてカード外から集まる（`intro.ts` の `enterBubbles` で開始）。
 * アニメーション軽減設定時は初期位置に静止表示する。
 *
 * 親（`SiteLayout` の本文カード）いっぱいに広がってコンテンツの背後に描画するため、親に `relative isolate` を付与する。
 * ページコンテンツ（`PageTransition`）はロゴ再生完了まで透明なため、その外側に配置する
 */
export function Bubbles() {
  const ref = useRef<HTMLDivElement>(null);
  useBubbleInteraction(ref);
  useResetOnLeave(ref);
  // 背景色のワイプでブランド色へ切り替わった領域にのみ表示する（`layout/brandWipe.ts`）
  return <BubbleField ref={ref} masked />;
}

/**
 * 円コンテナ（`ref`）がアンマウントされたら、次回マウント時にイントロから再生するようリセットする
 * （About ページのパネルへ引き継ぐ場合を除く。`intro.ts` の `leaveBubbles`）。開発時の StrictMode では要素を外さずに
 * クリーンアップのみ実行するため、実際に DOM から外れたことを確認する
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
 * ローディング画面に描画する円。ページ側の円はローディング画面の下に隠れるため、ランディングページではここにも
 * 本文カードと同じ位置・サイズ（およびブランドテーマ）で描画し、カード外まで表示する。同一 CSS で同時に動くため位置が同期する。
 * ローディング画面（`layout/Loading.tsx`）が本文カードの形状へクリッピングした後にページ側の円へ切り替える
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
