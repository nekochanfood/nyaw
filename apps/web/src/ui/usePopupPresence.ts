import { animate } from "animejs";
import { useCallback, useLayoutEffect, useRef } from "react";

import { type Duration, duration } from "@/motion/duration";
import { reducedMotion } from "@/motion/reducedMotion";

/**
 * 出入りのアニメーション設定。`axis` 方向に `offset` px ずれた位置からフェードしながら戻る。再生時間はトークン名か ms。
 * 退場は既定では即座に始まり後半で加速する（`in(3)`。小さなポップアップ向け）。画面を広く覆うものは
 * `exitEase` と `exitDelay`（ms）で、コンテンツが消えてから背面のレイヤーがゆっくり見えるように調整する
 */
export type Presence = {
  axis: "x" | "y";
  offset: number;
  enter: Duration | number;
  exit: Duration | number;
  enterEase?: string;
  exitEase?: string;
  exitDelay?: number;
};

const milliseconds = (time: Duration | number) =>
  typeof time === "number" ? time : duration(time);

export type Side = "top" | "bottom" | "left" | "right";

/** アンカーから離れる向きに `distance` px だけスライドする出入り */
export function slideFrom(side: Side, distance: number, enter: Duration, exit: Duration): Presence {
  const axis = side === "top" || side === "bottom" ? "y" : "x";
  // 下や右に出るものは、アンカー側（上や左）から現れる
  const offset = side === "bottom" || side === "right" ? -distance : distance;
  return { axis, offset, enter, exit };
}

/** 下に開くドロップダウンのメニュー */
export const DROPDOWN_PRESENCE = slideFrom("bottom", 12, "normal", "quick");

/** 上に開くドロップダウンのメニュー */
export const DROPUP_PRESENCE = slideFrom("top", 12, "normal", "quick");

/** 下に出るツールチップ */
export const TOOLTIP_PRESENCE = slideFrom("bottom", 8, "quick", "fast");

/**
 * Base UI は閉じたポップアップを `getAnimations()`（WAAPI）が終わるまで残してから DOM から外す。anime.js は WAAPI を
 * 使わないため、退場の間だけ空の WAAPI アニメーションを走らせて引き止め、戻り値を呼んで解放する。
 */
function holdPopup(el: Element) {
  // ponytail: 解放し忘れても10秒で外れる
  const hold = el.animate([], { duration: 10_000 });
  return () => hold.finish();
}

/**
 * Base UI のポップアップを anime.js で出し入れする。返す ref をポップアップに付け、Root は `open` で制御する。
 * `presence` はモジュールの定数を渡す。
 */
export function usePopupPresence<T extends HTMLElement>(open: boolean, presence: Presence) {
  const {
    axis,
    offset,
    enter,
    exit,
    enterEase = "out(3)",
    exitEase = "in(3)",
    exitDelay = 0,
  } = presence;
  const elRef = useRef<T | null>(null);
  const release = useRef<(() => void) | null>(null);
  const justMounted = useRef(false);

  // ポップアップは開くたびに挿入される。入場は ref が付いた時点（描画の前）に始める
  const ref = useCallback(
    (el: T | null) => {
      elRef.current = el;
      if (!el) return;
      justMounted.current = true;
      if (reducedMotion()) return;
      animate(el, {
        opacity: [0, 1],
        [axis]: [offset, 0],
        duration: milliseconds(enter),
        ease: enterEase,
      });
    },
    [axis, offset, enter, enterEase],
  );

  useLayoutEffect(() => {
    const el = elRef.current;
    const mounted = justMounted.current;
    justMounted.current = false;
    if (!el || (open && mounted)) return;
    const done = () => {
      release.current?.();
      release.current = null;
    };
    if (reducedMotion()) return done();
    // 退場の途中で開き直したときは、今の状態から戻す。引き止めは戻りきってから放す
    if (!open) release.current ??= holdPopup(el);
    const anim = animate(el, {
      opacity: open ? 1 : 0,
      [axis]: open ? 0 : offset,
      duration: milliseconds(open ? enter : exit),
      delay: open ? 0 : exitDelay,
      ease: open ? enterEase : exitEase,
      onComplete: done,
    });
    return () => {
      anim.cancel();
    };
  }, [open, axis, offset, enter, exit, enterEase, exitEase, exitDelay]);

  return ref;
}
