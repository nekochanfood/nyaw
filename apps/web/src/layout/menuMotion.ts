import { animate, spring, stagger } from "animejs";

import { cornerNotches, menuNotchPath, NOTCH_GAP } from "@/layout/CornerNotch";
import { reducedMotion } from "@/motion/reducedMotion";

/**
 * メニューの開閉。左上のボタン（閉じた姿はボタンと同じ大きさの円）が、同じ左上の角を保ったまま広がってメニューの面になり、
 * 閉じるときは、ばねでボタンの大きさまで縮む。面が動く間、本文のカードの左上の凹み（CornerNotch）は、面の今の大きさを
 * 空き（NOTCH_GAP）を空けて囲む形に毎フレーム計算し直す（menuNotchPath）。中身は、少しぼかした姿から遅れて澄んで現れる。
 * 面（data-menu-panel）は閉じた姿の大きさを CSS で持ち、中身の箱（その最初の子）の大きさが開いた姿の大きさになる
 */
export const OPEN_MS = 560;
/*
  閉じるときは、ばね（Material の motion physics と同じく、勢いを持って縮み、ボタンの大きさで受け止められて、行き過ぎてから戻る）。
  高さのほうが少し大きく行き過ぎる。ばねが落ち着くまでの間（CLOSE_MS）は、面を残す
*/
const closeSpring = (bounce: number) => spring({ bounce, duration: 260 });
const CLOSE_BOUNCE = { w: 0.25, h: 0.35 };
export const CLOSE_MS = Math.ceil(
  Math.max(
    closeSpring(CLOSE_BOUNCE.w).settlingDuration,
    closeSpring(CLOSE_BOUNCE.h).settlingDuration,
  ),
);
const ITEM_BLUR = 8;
const ITEM_DELAY = 120;
const ITEM_STAGGER = 28;

const lerp = (from: number, to: number, t: number) => from + (to - from) * t;

export function menuMotion(popup: HTMLElement) {
  const panel = popup.querySelector<HTMLElement>("[data-menu-panel]")!;
  const content = panel.firstElementChild as HTMLElement;
  const items = [...panel.querySelectorAll<HTMLElement>("[data-menu-item]")];
  const notches = cornerNotches("top-left");
  // 閉じた姿はボタンの円。開いた姿の高さは、窓に収まるまでにする
  const closed = panel.offsetWidth;
  const radius = closed / 2;
  const size = { w: 0, h: 0 };
  let anim: ReturnType<typeof animate> | undefined;
  let itemAnim: ReturnType<typeof animate> | undefined;

  const target = () => ({
    w: content.offsetWidth,
    h: Math.min(content.offsetHeight, popup.clientHeight - 2 * NOTCH_GAP),
  });

  const draw = () => {
    const to = target();
    const w = lerp(closed, to.w, size.w);
    const h = lerp(closed, to.h, size.h);
    panel.style.width = `${w}px`;
    panel.style.height = `${h}px`;
    const closedNow = size.w === 0 && size.h === 0;
    for (const { notch, path } of notches) {
      if (closedNow) {
        path.setAttribute("d", path.dataset.final!);
        continue;
      }
      path.setAttribute(
        "d",
        menuNotchPath(w + 2 * NOTCH_GAP, h + 2 * NOTCH_GAP, radius + NOTCH_GAP),
      );
      notch.style.opacity = "1";
    }
  };

  const set = (open: boolean) => {
    anim?.cancel();
    itemAnim?.cancel();
    const to = open ? 1 : 0;
    panel.style.overflowY = "hidden";
    const done = () => {
      draw();
      if (open) panel.style.overflowY = "auto";
    };
    if (reducedMotion()) {
      size.w = size.h = to;
      for (const item of items) item.style.opacity = String(to);
      return done();
    }
    anim = animate(size, {
      w: { to, ease: open ? "outBack(0.9)" : closeSpring(CLOSE_BOUNCE.w) },
      h: { to, ease: open ? "outBack(0.7)" : closeSpring(CLOSE_BOUNCE.h) },
      duration: open ? OPEN_MS : CLOSE_MS,
      onUpdate: draw,
      onComplete: done,
    });
    itemAnim = animate(items, {
      opacity: to,
      filter: open ? "blur(0px)" : `blur(${ITEM_BLUR}px)`,
      duration: open ? 360 : 140,
      ease: "out(2)",
      delay: open ? stagger(ITEM_STAGGER, { start: ITEM_DELAY }) : 0,
      onComplete: () => {
        if (open) for (const item of items) item.style.filter = "";
      },
    });
  };

  // 開く前の姿（ボタンと同じ円。中身は見えない）
  for (const item of items) {
    item.style.opacity = "0";
    item.style.filter = `blur(${ITEM_BLUR}px)`;
  }
  draw();

  return {
    open: () => set(true),
    close: () => set(false),
    /** 動きを止める。面が残るのは閉じ終わるまでで、凹みはボタンの形に戻る */
    cancel() {
      anim?.cancel();
      itemAnim?.cancel();
      size.w = size.h = 0;
      draw();
    },
  };
}
