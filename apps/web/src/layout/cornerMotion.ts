import { animate } from "animejs";

import {
  cornerNotches,
  NOTCH_FILLET,
  NOTCH_GAP,
  type NotchCorner,
  rowNotchPath,
} from "@/layout/CornerNotch";
import { reducedMotion } from "@/motion/reducedMotion";

/**
 * 本文のカードの角に置くボタン（左上のメニュー、右上の見出しの一覧、右下のページの先頭へ戻る）の出入り。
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
/** ボタンに乗せたとき（ホバー）と押している間の大きさ。凹みも一緒に大きさを変える */
const HOVER_SCALE = 1.08;
const PRESS_SCALE = 0.92;
/** ラベルを見せて伸びる時間と、戻る時間（ms） */
const STRETCH_MS = 360;
const STRETCH_BACK_MS = 260;

type SetOptions = {
  /** 動き出すまでの待ち（ms） */
  delay?: number;
  /** 出終わったときに呼ぶ */
  onShown?: () => void;
  /** しまい終わったときに呼ぶ */
  onHidden?: () => void;
};

/**
 * `slot` は、動かすボタンを包む要素（CornerSlot）。`corner` の凹み（CornerNotch）の曲線を、ボタンに合わせて更新する。
 * 作った時点では隠れた状態にする。出ている間は、ボタンに乗せると少し大きくなり、押している間は少し小さくなる。
 * メニューが広がっている間（凹みに data-held が付く間）は、凹みを描かない（メニューが描く）。
ボタンの中に `[data-corner-label]` があると、ホバー（とキーボードのフォーカス）で、ボタンが角と反対側へ伸びてラベルを見せる。凹みも同じ長さの長い形になる。
 * 伸びる長さはラベルの幅で、スロットの幅は CSS の変数 --extend（styles の calc）で受ける。大きさの変化の軸は、角の側の円の中心にする
 */
export function cornerMotion(corner: NotchCorner, slot: HTMLElement) {
  // ホバーで見せるラベル（ボタンの中にある）。なければ伸びない
  const label = slot.querySelector<HTMLElement>("[data-corner-label]");
  // 角から外へ離れる向き
  const outX = corner === "top-left" ? -1 : 1;
  const outY = corner === "bottom-right" ? 1 : -1;
  const notches = cornerNotches(corner);
  // move: 位置（0 で外、1 で定位置）、scale: 大きさ（0 で SCALE、1 で元の大きさ）
  // touch: ホバーと押下による倍率
  const state = { move: 0, scale: 0, touch: 1, expand: 0 };
  // 伸び切ったときに足す長さ（px）。伸び始めるたびにラベルの幅を測る
  let extra = 0;
  let anim: ReturnType<typeof animate> | undefined;
  let shown = false;

  const draw = () => {
    const { move, scale } = state;
    const away = SHIFT * (1 - move);
    const size = (SCALE + (1 - SCALE) * scale) * state.touch;
    const hidden = move <= 0 && scale <= 0;
    const settled = move === 1 && scale === 1 && state.touch === 1 && state.expand === 0;
    const stretch = extra * state.expand;
    if (label) {
      slot.style.setProperty("--extend", `${stretch}px`);
      label.style.opacity = String(Math.min(Math.max((state.expand - 0.3) / 0.7, 0), 1));
    }
    slot.style.visibility = hidden ? "hidden" : "";
    slot.style.transform = settled
      ? ""
      : `translate(${outX * away}px, ${outY * away}px) scale(${size})`;
    for (const { notch, path, button } of notches) {
      if (notch.dataset.held !== undefined) continue;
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
      // 左上の並びのボタン（RowButton）は、メニューと一緒には大きくならない
      const row = corner === "top-left" ? 1 : size;
      path.setAttribute("d", rowNotchPath(notch, center, radius, fillet, row, stretch * size));
    }
  };
  draw();

  // ホバーと押下。押している間が優先。動きを減らす設定では大きさを変えない
  let touchAnim: ReturnType<typeof animate> | undefined;
  let expandAnim: ReturnType<typeof animate> | undefined;
  let hovering = false;
  let focused = false;
  let pressing = false;
  const stretchTo = () => {
    if (!label) return;
    const to = hovering || focused ? 1 : 0;
    if (to === 1) extra = label.offsetWidth;
    expandAnim?.cancel();
    if (reducedMotion()) {
      state.expand = to;
      draw();
      return;
    }
    expandAnim = animate(state, {
      expand: to,
      duration: to ? STRETCH_MS : STRETCH_BACK_MS,
      ease: "outCubic",
      onUpdate: draw,
      onComplete: draw,
    });
  };
  const touch = () => {
    if (reducedMotion()) return;
    touchAnim?.cancel();
    touchAnim = animate(state, {
      touch: pressing ? PRESS_SCALE : hovering ? HOVER_SCALE : 1,
      duration: pressing ? 120 : 400,
      ease: pressing ? "out(3)" : "outBack(2)",
      onUpdate: draw,
      onComplete: draw,
    });
  };
  const on = (type: string, fn: (e: PointerEvent) => void) => {
    slot.addEventListener(type, fn as EventListener);
    return () => slot.removeEventListener(type, fn as EventListener);
  };
  const off = [
    on("pointerenter", (e) => {
      hovering = e.pointerType === "mouse";
      touch();
      stretchTo();
    }),
    on("pointerleave", () => {
      hovering = pressing = false;
      touch();
      stretchTo();
    }),
    on("pointerdown", (e) => {
      pressing = true;
      touch();
      // 押している間はボタンが縮んで、縁を押したときは指（ポインター）がボタンの外に出てしまい、離した先がボタンでなくなって
      // クリックにならない。ポインターをボタンに捕まえて、離したときもボタンが受け取るようにする（タッチは最初から捕まる）
      if (e.pointerType !== "touch")
        (e.target as Element).closest("button")?.setPointerCapture(e.pointerId);
    }),
    on("pointerup", () => {
      pressing = false;
      touch();
    }),
    on("pointercancel", () => {
      pressing = false;
      touch();
    }),
  ];
  // キーボードのフォーカスでも、ホバーと同じく伸ばす
  const focusIn = (e: FocusEvent) => {
    focused = (e.target as Element).matches(":focus-visible");
    stretchTo();
  };
  const focusOut = () => {
    focused = false;
    stretchTo();
  };
  slot.addEventListener("focusin", focusIn);
  slot.addEventListener("focusout", focusOut);
  // メニューが凹みを返したときやボタンの実寸が変わったときは、描き直す
  const redraw = new MutationObserver(draw);
  for (const { notch } of notches)
    redraw.observe(notch, {
      attributeFilter: ["data-held", "data-button", "data-extend", "data-drop"],
    });
  const dispose = () => {
    for (const remove of off) remove();
    slot.removeEventListener("focusin", focusIn);
    slot.removeEventListener("focusout", focusOut);
    redraw.disconnect();
    touchAnim?.cancel();
    expandAnim?.cancel();
  };

  return {
    /** 出す（true）か、しまう（false）。すでにその状態なら何もしない */
    set(show: boolean, { delay = 0, onShown, onHidden }: SetOptions = {}) {
      if (show === shown) return;
      shown = show;
      anim?.cancel();
      const to = show ? 1 : 0;
      if (reducedMotion()) {
        state.move = state.scale = to;
        draw();
        (show ? onShown : onHidden)?.();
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
          (show ? onShown : onHidden)?.();
        },
      });
    },
    /** 動きを止めて、出した状態（定位置）に置く */
    settle() {
      anim?.cancel();
      dispose();
      state.touch = 1;
      state.expand = 0;
      shown = true;
      state.move = state.scale = 1;
      draw();
    },
    /** 動きを止める */
    cancel() {
      anim?.cancel();
      dispose();
    },
  };
}
