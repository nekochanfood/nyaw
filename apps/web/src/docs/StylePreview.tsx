import { useEffect, useRef } from "react";

import {
  buildStyleLottie,
  type DashboardStyleName,
  STYLE_LOTTIE_HEIGHT,
  STYLE_LOTTIE_WIDTH,
} from "@/docs/styleLottie";
import { reducedMotion } from "@/motion/reducedMotion";

/**
 * アプリの設定画面と同じ Lottie アニメーションで、イマーシブスタイル／コンパクトスタイルの開閉を見せる。
 * 動きを減らす設定では最初のフレーム（開いた状態）で静止表示する。
 */
export function StylePreview({ style, alt }: { style: DashboardStyleName; alt: string }) {
  const containerRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;
    let cancelled = false;
    let destroy: (() => void) | undefined;
    let observer: IntersectionObserver | undefined;

    void import("lottie-web/build/player/lottie_svg").then(({ default: lottie }) => {
      if (cancelled) return;
      const reduced = reducedMotion();
      const anim = lottie.loadAnimation({
        container,
        renderer: "svg",
        loop: !reduced,
        autoplay: false,
        animationData: buildStyleLottie(style),
      });
      anim.setSubframe(false);
      container.querySelector("svg")?.style.setProperty("transform", "none");
      if (reduced) {
        anim.goToAndStop(0, true);
      } else {
        // 開いた状態からすぐ開閉の動きが見えるよう、閉じる直前のフレームから再生を始める
        anim.goToAndPlay(90, true);
        if (typeof IntersectionObserver !== "undefined") {
          observer = new IntersectionObserver(
            ([entry]) => {
              if (entry?.isIntersecting) anim.play();
              else anim.pause();
            },
            { threshold: 0.1 },
          );
          observer.observe(container);
        }
      }
      destroy = () => {
        observer?.disconnect();
        anim.destroy();
      };
    });

    return () => {
      cancelled = true;
      destroy?.();
    };
  }, [style]);

  return (
    <figure
      aria-label={alt}
      className="my-4 flex rounded-(--radius-xl) bg-card p-2.5 sm:my-5 sm:p-4"
    >
      <div className="mx-auto flex w-full items-center justify-center rounded-(--radius-lg) bg-frame px-6 py-4">
        <div
          ref={containerRef}
          aria-hidden
          className="w-full max-w-80"
          style={{ aspectRatio: `${STYLE_LOTTIE_WIDTH} / ${STYLE_LOTTIE_HEIGHT}` }}
        />
      </div>
    </figure>
  );
}
