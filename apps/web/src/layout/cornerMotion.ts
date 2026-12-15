import { animate } from "animejs";

import { NOTCH_FILLET, NOTCH_GAP, type NotchCorner, notchPath } from "@/layout/CornerNotch";
import { reducedMotion } from "@/motion/reducedMotion";

/**
 * 本文のカードの角に置くボタン（左上のメニュー、右下のページの先頭へ戻る）の出入り。
 * ボタンは、角と反対側の外へ離れた小さい姿（SHIFT、SCALE）から、角へ動きながら大きくなり、カードにめり込むように現れる。
 * 動くのはボタンだけで、角の凹み（CornerNotch）は定位置のまま、ボタンの今の位置と大きさから曲線を毎フレーム計算し直す。
 * 大きさは行き過ぎない曲線（circ）、位置は行き過ぎる曲線（back）で動かす。消えるときは、どちらも逆向きにする。
 * 登場の始めの隠し方は、使う側が持つ（styles.css の .motion、ScrollTop）。ここの SHIFT、SCALE と合わせる
 */
/** 出る前の位置（角から外へ離れる距離。px）と大きさ */
export const SHIFT = 100;
export const SCALE = 0.2;
const IN_MS = 700;
const OUT_MS = 450;

type SetOptions = {
  /** 動き出すまでの待ち（ms） */
  delay?: number;
  /** 出終わったときに呼ぶ */
  onShown?: () => void;
};

/**
 * `slot` は、動かすボタンを包む要素（CornerSlot）。`corner` の凹み（CornerNotch）の曲線を、ボタンに合わせて更新する。
 * 作った時点では隠れた状態にする
 */
export function cornerMotion(corner: NotchCorner, slot: HTMLElement) {
  // 角から外へ離れる向き（左上の角は上へ、右下の角は下へ）
  const outward = corner === "top-left" ? -1 : 1;
  const notches = [...document.querySelectorAll<SVGElement>(`[data-notch="${corner}"]`)].map(
    (notch) => ({
      notch,
      path: notch.querySelector("path")!,
      button: Number(notch.dataset.button),
    }),
  );
  // move: 位置（0 で外、1 で定位置）、scale: 大きさ（0 で SCALE、1 で元の大きさ）
  const state = { move: 0, scale: 0 };
  let anim: ReturnType<typeof animate> | undefined;
  let shown = false;

  const draw = () => {
    const { move, scale } = state;
    const away = SHIFT * (1 - move);
    const size = SCALE + (1 - SCALE) * scale;
    const hidden = move <= 0 && scale <= 0;
    const settled = move === 1 && scale === 1;
    slot.style.visibility = hidden ? "hidden" : "";
    slot.style.transform = settled
      ? ""
      : `translate(${outward * away}px, ${outward * away}px) scale(${size})`;
    for (const { notch, path, button } of notches) {
      notch.style.opacity = hidden ? "0" : "1";
      if (hidden) continue;
      if (settled) {
        path.setAttribute("d", path.dataset.final!);
        continue;
      }
      // 角からの距離で考える。ボタンの中心は、定位置から away だけ角を離れ、半径は大きさに比例する
      const rest = button / 2 + NOTCH_GAP;
      const center = rest - away;
      const radius = (button / 2) * size + NOTCH_GAP;
      // 角に近づくほど、左辺と上辺へつなぐ円弧を大きくする（定位置で NOTCH_FILLET）
      const fillet = NOTCH_FILLET * Math.min(Math.max(center / rest, 0), 1);
      path.setAttribute("d", notchPath(center, radius, fillet));
    }
  };
  draw();

  return {
    /** 出す（true）か、しまう（false）。すでにその状態なら何もしない */
    set(show: boolean, { delay = 0, onShown }: SetOptions = {}) {
      if (show === shown) return;
      shown = show;
      anim?.cancel();
      const to = show ? 1 : 0;
      if (reducedMotion()) {
        state.move = state.scale = to;
        draw();
        if (show) onShown?.();
        return;
      }
      anim = animate(state, {
        move: { to, ease: show ? "outBack(1.4)" : "inBack(1.4)" },
        scale: { to, ease: show ? "outCirc" : "inCirc" },
        duration: show ? IN_MS : OUT_MS,
        delay,
        onUpdate: draw,
        onComplete: () => {
          draw();
          if (show) onShown?.();
        },
      });
    },
    /** 動きを止めて、出した状態（定位置）に置く */
    settle() {
      anim?.cancel();
      shown = true;
      state.move = state.scale = 1;
      draw();
    },
    /** 動きを止める */
    cancel() {
      anim?.cancel();
    },
  };
}
