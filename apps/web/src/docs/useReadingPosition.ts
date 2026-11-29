import { useEffect, useRef, useState } from "react";

import { fitPositions, readingPosition } from "@/docs/tocProgress";
import { tween } from "@/docs/tween";

/** 見出しへ移動した位置から、読んでいるとみなす位置まで下げる距離（px） */
const READING_MARGIN = 40;
/** 本文（fumadocs-ui の DocsBody） */
const BODY = "#nd-page .prose";

export type Reading = ReturnType<typeof useReadingPosition>;

/**
 * 見出しの上端がここより上に来たら読んでいるとみなす。見出しへ移動した位置（固定した帯の下。
 * scroll-padding-top と見出しの scroll-margin-top）より少し下で、帯の高さは画面の幅で変わる
 */
function readingLine(heading: Element) {
  const padding = parseFloat(getComputedStyle(document.documentElement).scrollPaddingTop) || 0;
  const margin = parseFloat(getComputedStyle(heading).scrollMarginTop) || 0;
  return padding + margin + READING_MARGIN;
}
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
    // 項目を押した移動で、位置を送っている間の止める関数
    let stopTween: (() => void) | undefined;
    let idle: ReturnType<typeof setTimeout> | undefined;
    let jumping = false;

    const show = (value: number) => {
      shown = value;
      setPosition(value);
    };
    const update = () => {
      frame = 0;
      const positions = headings.map((id) => {
        const heading = document.getElementById(id);
        if (!heading) return Infinity;
        return scrollY + heading.getBoundingClientRect().top - readingLine(heading);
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
      stopTween?.();
      stopTween = undefined;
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
      else if (!stopTween) waitIdle();
    };
    const interrupt = () => {
      if (!jumping) return;
      stopJump();
      schedule();
    };

    jump.current = (index) => {
      stopJump();
      jumping = true;
      const done = () => {
        stopTween = undefined;
        waitIdle();
      };
      stopTween = tween(shown, index, show, { done });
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
