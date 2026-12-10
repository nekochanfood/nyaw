import { useEffect, useEffectEvent, useRef, useState } from "react";

import { reducedMotion } from "@/motion/reducedMotion";

/** 右の見出しの一覧の点を順に点灯、消灯させる時間（ms）。移る点の数が多いほど長くし、上限を置く */
export const outlineDuration = (steps: number) => Math.min(700, 150 + 120 * Math.abs(steps));

/** 左の目次の線を伸び縮みさせる時間（ms）。ease-in-out の緩急がわかる長さにする */
export const MAX_LINE_DURATION = 900;
export const lineDuration = (steps: number) =>
  Math.min(MAX_LINE_DURATION, 380 + 120 * Math.abs(steps));

/** 時間の割合（0 から 1）を、進み具合の割合にする */
type Ease = (progress: number) => number;

export const linear: Ease = (progress) => progress;
/** ゆっくり動き出し、中ほどを一気に進んで、ゆっくり止まる（円弧の ease-in-out） */
export const easeInOutCirc: Ease = (progress) =>
  progress < 0.5
    ? (1 - Math.sqrt(1 - (2 * progress) ** 2)) / 2
    : (1 + Math.sqrt(1 - (2 - 2 * progress) ** 2)) / 2;

/**
 * `from` から `to` まで値を `ease` の緩急で送り、描画のたびに `show` に渡す。着いたら `done` を呼ぶ。
 * 動きを減らす設定では、次の描画ですぐに `to` にする。戻り値を呼ぶと止める
 */
export function tween(
  from: number,
  to: number,
  show: (value: number) => void,
  {
    ease = linear,
    time = outlineDuration,
    done,
  }: { ease?: Ease; time?: (steps: number) => number; done?: () => void } = {},
) {
  const duration = reducedMotion() ? 0 : time(to - from);
  const start = performance.now();
  let frame = requestAnimationFrame(function step(now) {
    const progress = duration ? Math.min(1, Math.max(0, (now - start) / duration)) : 1;
    show(from + (to - from) * ease(progress));
    if (progress < 1) frame = requestAnimationFrame(step);
    else done?.();
  });
  return () => cancelAnimationFrame(frame);
}

/**
 * `target` が変わると、前の値から ease-in-out（circ）で順に送る値。最初の描画では送らない。`delay`（ms）は、
 * 動き出すまでの待ち時間で、ほかの値の動きが終わってから動かすのに使う。動きを減らす設定では待たない。
 * `initial` は最初の値で、`target` と違えば、最初の描画のあとに `target` へ送る。
 * `intro` が指定された場合は、最初の動きだけに `intro` を使い、以降の動きでは `delay` を使う
 */
export function useSteppedValue(
  target: number,
  delay = 0,
  initial = target,
  intro: number | null = null,
) {
  const [value, setValue] = useState(initial);
  const shown = useRef(initial);
  const started = useRef(false);
  // 待ち時間は動きを始めるときに決め、親からの待ち時間が消えてもやり直さない
  const readDelay = useEffectEvent(() => {
    if (!started.current && intro !== null) {
      started.current = true;
      return intro;
    }
    started.current = true;
    return delay;
  });
  useEffect(() => {
    if (shown.current === target) return;
    const wait = readDelay();
    const show = (next: number) => {
      shown.current = next;
      setValue(next);
    };
    const run = () =>
      tween(shown.current, target, show, { ease: easeInOutCirc, time: lineDuration });
    if (!wait || reducedMotion()) return run();
    let stop = () => {};
    const timer = setTimeout(() => (stop = run()), wait);
    return () => {
      clearTimeout(timer);
      stop();
    };
  }, [target]);
  return value;
}
