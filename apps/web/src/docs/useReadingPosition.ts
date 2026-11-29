import { useEffect, useRef, useState } from "react";

import { fitPositions, readingPosition } from "@/docs/tocProgress";
import { reducedMotion } from "@/motion/reducedMotion";

/** 見出しの上端がここ（px）より上に来たら読んでいるとみなす。見出しへ移動した位置より少し下 */
const READING_LINE = 120;
/** 本文（fumadocs-ui の DocsBody） */
const BODY = "#nd-page .prose";
/** 項目を押して移動するときに、位置を送る時間の上限（ms） */
const MAX_TWEEN_MS = 700;
/** 項目を押した移動で、スクロールがこの時間（ms）止まったら、スクロールの位置への追従に戻す */
const IDLE_MS = 150;

/**
 * 見出し `ids` を読み進めた位置（tocProgress の readingPosition）。スクロールに追従する。
 *
 * `jumpTo` は、項目を押して見出しへ移るときに呼ぶ。移動の間はスクロールの位置を使わず、今の位置から
 * 押した見出しまで順に送る。途中の見出しの点が 1 つずつ点灯、消灯する。利用者がスクロールを始めたら、
 * すぐに追従に戻る
 */
export function useReadingPosition(ids: string[]) {
  const [position, setPosition] = useState(-1);
  const jump = useRef((_index: number) => {});
  const key = ids.join("\n");

  useEffect(() => {
    const headings = key.split("\n");
    let shown = -1;
    let frame = 0;
    let tween = 0;
    let idle: ReturnType<typeof setTimeout> | undefined;
    let jumping = false;

    const show = (value: number) => {
      shown = value;
      setPosition(value);
    };
    const update = () => {
      frame = 0;
      const positions = headings.map((id) => {
        const top = document.getElementById(id)?.getBoundingClientRect().top ?? Infinity;
        return scrollY + top - READING_LINE;
      });
      const body = document.querySelector(BODY)?.getBoundingClientRect();
      const end = body ? scrollY + body.bottom - innerHeight : Infinity;
      const fitted = fitPositions(positions, end);
      show(
        readingPosition(
          fitted.map((position) => position - scrollY),
          0,
        ),
      );
    };
    const schedule = () => {
      frame ||= requestAnimationFrame(update);
    };
    const stopJump = () => {
      jumping = false;
      cancelAnimationFrame(tween);
      tween = 0;
      clearTimeout(idle);
    };
    // 追従に戻しても、次にスクロールするまでは押した見出しのままにする。ページの末尾に近い見出しは、
    // 読む位置まで届かない
    const waitIdle = () => {
      clearTimeout(idle);
      idle = setTimeout(stopJump, IDLE_MS);
    };
    const onScroll = () => {
      if (!jumping) schedule();
      else if (!tween) waitIdle();
    };
    const interrupt = () => {
      if (!jumping) return;
      stopJump();
      schedule();
    };

    jump.current = (index) => {
      stopJump();
      jumping = true;
      const from = shown;
      const duration = reducedMotion()
        ? 0
        : Math.min(MAX_TWEEN_MS, 150 + 120 * Math.abs(index - from));
      const start = performance.now();
      const step = (now: number) => {
        const progress = duration ? Math.min(1, Math.max(0, (now - start) / duration)) : 1;
        show(from + (index - from) * progress);
        if (progress < 1) {
          tween = requestAnimationFrame(step);
        } else {
          tween = 0;
          waitIdle();
        }
      };
      tween = requestAnimationFrame(step);
    };

    update();
    addEventListener("scroll", onScroll, { passive: true });
    addEventListener("resize", schedule);
    addEventListener("wheel", interrupt, { passive: true });
    addEventListener("touchstart", interrupt, { passive: true });
    return () => {
      stopJump();
      cancelAnimationFrame(frame);
      removeEventListener("scroll", onScroll);
      removeEventListener("resize", schedule);
      removeEventListener("wheel", interrupt);
      removeEventListener("touchstart", interrupt);
    };
  }, [key]);

  return { position, jumpTo: (index: number) => jump.current(index) };
}
