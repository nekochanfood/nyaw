import { animate, spring, stagger } from "animejs";

import {
  cornerNotches,
  NOTCH_FILLET,
  NOTCH_GAP,
  notchCurve,
  notchPath,
} from "@/layout/CornerNotch";
import { reducedMotion } from "@/motion/reducedMotion";

/**
 * メニューの開閉。左上のボタンが、メニューの面へ形を変える。ボタンの円は、メニューが現れる位置の中央へ動きながら、大きくなって
 * 角丸の四角になる。動く中心は大きさより先に着き、途中は丸いかたまりが中央へ向かいながら広がる（四辺のどれも角に張り付かない）。
 * 中身は開いた姿の位置に置いたまま、面がその上を動いて見せる（面の動きと逆向きに動かす）。少しぼかした姿から遅れて澄んで現れる。
 * 面は本文のカードを押しのけず、カードの上に前へ出る（影は持たない。背後はベールで暗くする）。ボタンが前に出たら、押し込んでいた凹み（CornerNotch）は、
 * 縮めも薄れさせもせず、曲線の各点を窓の本来の角の丸み（外枠の内側の角）の点へ向かって毎フレーム計算し直して、滑らかに本来の形へ戻す。
 * 閉じるときは、面がボタンの円に近づいてから、凹みが角から押し込まれるように戻る。
 * 閉じるときは、ばね（Material の motion physics と同じく、勢いを持って縮み、ボタンで受け止められて、行き過ぎてから戻る）。
 * 行き過ぎで面が左上へずれるとき、凹みも一緒にずれる。ばねが落ち着くまでの間（CLOSE_MS）は、面を残す。
 * 面（data-menu-panel）は左上をボタンの左上に合わせて置き、中身の箱（data-menu-content）の大きさが開いた姿の大きさになる
 */
/** 中心が着くまでの時間。大きさ（OPEN_MS）より先に着くよう、OPEN_MS の 7 割弱にする */
export const TRAVEL_MS = 270;
const closeSpring = (bounce = 0.3) => spring({ bounce, duration: 260 });
export const CLOSE_MS = Math.ceil(closeSpring().settlingDuration);
/** 開くときの長さは、閉じるときの見た目の長さ（ばねの動きが見えなくなるまで。約 400ms）にそろえる。CLOSE_MS は尾の細かい揺れまで含む */
export const OPEN_MS = 400;
/** 凹みが本来の形へ戻る時間、閉じるときに凹みが戻り始めるまでの待ちと、戻る時間（ms） */
const HEAL_MS = 200;
/** 凹みの曲線をたどる点の数 */
const CURVE_POINTS = 48;
const PUSH_BACK_DELAY = 130;
const PUSH_BACK_MS = 360;
const ITEM_BLUR = 8;
const ITEM_DELAY = 120;
const ITEM_STAGGER = 28;
/** 閉じるとき、中身は縮む前にぼかさず素早く消し、アイコンは面が小さくなってから現れる（重ならないように） */
const ITEM_FADE_MS = 90;
const ICON_DELAY = 140;
/** 背後のベールが出る時間と、消える時間（ms） */
const VEIL_IN_MS = 320;
const VEIL_OUT_MS = 280;

const lerp = (from: number, to: number, t: number) => from + (to - from) * t;
const clamp01 = (t: number) => Math.min(Math.max(t, 0), 1);

export function menuMotion(popup: HTMLElement) {
  const panel = popup.querySelector<HTMLElement>("[data-menu-panel]")!;
  const content = panel.querySelector<HTMLElement>("[data-menu-content]")!;
  const items = [...panel.querySelectorAll<HTMLElement>("[data-menu-item]")];
  // 閉じた姿のボタンの絵（ハンバーガー）。面の中心にあり、開くとすぐ消え、縮む間に現れて戻る
  const icon = panel.querySelector<HTMLElement>("[data-menu-icon]")!;
  // 背後の画面全体のベール。メニューが出ている間、背後を暗くしてメニューに目を向けさせる
  const veil = popup.parentElement!.querySelector<HTMLElement>("[data-menu-veil]")!;
  veil.style.opacity = "0";
  let veilAnim: ReturnType<typeof animate> | undefined;
  const trigger = document.querySelector<HTMLElement>("[data-menu-trigger]")!;
  let hideFrame: number | undefined;
  const notches = cornerNotches("top-left");
  // 凹みはメニューが描く（左上のボタンの動き cornerMotion は、この間は描かない）
  for (const { notch } of notches) notch.dataset.held = "";
  const closed = trigger.offsetWidth;
  const radius = closed / 2;
  // w、h: 大きさの広がり具合（0 でボタンの円、1 で開いた姿）、travel: 中心の動き（0 でボタンの中心、1 で開いた姿の中心）、
  // push: 本文のカードへの押し込み（凹み）の大きさ（1 でボタンの凹み、0 で押し込まない）、
  // heal: 凹みが本来の角の形へ戻った度合い（0 でボタンの凹み、1 で戻りきった）
  const state = { w: 0, h: 0, travel: 0, push: 1, heal: 0 };
  const band = document.querySelector<HTMLElement>("[data-frame-band]");
  const corner = band ? parseFloat(getComputedStyle(band).borderTopLeftRadius) || 0 : 0;
  let healFrom: number[][] | null = null;
  let anim: ReturnType<typeof animate> | undefined;
  let itemAnim: ReturnType<typeof animate> | undefined;
  let iconAnim: ReturnType<typeof animate> | undefined;

  // 凹みの曲線の点を、窓の本来の角（半径 corner の 1/4 円）の同じ割合の点へ、heal だけ寄せる
  const healPath = (from: number[][], heal: number) => {
    if (heal >= 1) return "";
    const to = from.map((_, i) => {
      const phi = (i / CURVE_POINTS) * (Math.PI / 2);
      return [corner * (1 - Math.cos(phi)), corner * (1 - Math.sin(phi))];
    });
    const points = from.map(([x, y], i) => [lerp(x, to[i][0], heal), lerp(y, to[i][1], heal)]);
    const far = 40;
    return (
      `M${-far} ${-far} L${-far} ${points[0][1].toFixed(2)} ` +
      points.map(([x, y]) => `L${x.toFixed(2)} ${y.toFixed(2)}`).join(" ") +
      ` L${points[CURVE_POINTS][0].toFixed(2)} ${-far} Z`
    );
  };
  const sampleCurve = (curve: string) => {
    if (!curve || !notches[0]) return null;
    const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
    path.setAttribute("d", curve);
    notches[0].notch.appendChild(path);
    const length = path.getTotalLength();
    const points = Array.from({ length: CURVE_POINTS + 1 }, (_, i) => {
      const p = path.getPointAtLength((length * i) / CURVE_POINTS);
      return [p.x, p.y];
    });
    path.remove();
    return points;
  };

  const draw = () => {
    const width = content.offsetWidth;
    const height = Math.min(content.offsetHeight, popup.clientHeight - 2 * NOTCH_GAP);
    // 縮みすぎ（ばねの行き過ぎ）は、縦横を同じ px だけにする（縦に潰れた形にしない）
    const dip =
      (Math.min(state.w, 0) * (width - closed) + Math.min(state.h, 0) * (height - closed)) / 2;
    const w = lerp(closed, width, Math.max(state.w, 0)) + dip;
    const h = lerp(closed, height, Math.max(state.h, 0)) + dip;
    // 面の中心を、ボタンの中心から開いた姿の中心へ動かす。左上は、窓の角から空き NOTCH_GAP の所が元の位置
    const cx = lerp(NOTCH_GAP + radius, NOTCH_GAP + width / 2, state.travel);
    const cy = lerp(NOTCH_GAP + radius, NOTCH_GAP + height / 2, state.travel);
    const tx = cx - w / 2 - NOTCH_GAP;
    const ty = cy - h / 2 - NOTCH_GAP;
    const grown = clamp01((state.w + state.h) / 2);
    panel.style.width = `${w}px`;
    panel.style.height = `${h}px`;
    // 角の丸みは、丸いかたまり（短い辺の半分）から、開いた姿の丸み（ボタンの半径）へ変わる
    panel.style.borderRadius = `${Math.min(lerp(Math.min(w, h) / 2, radius, grown), w / 2, h / 2)}px`;
    panel.style.transform = `translate(${tx}px, ${ty}px)`;
    // 中身は開いた姿の位置に置いたまま、面がその上を動く
    content.style.transform = tx || ty ? `translate(${-tx}px, ${-ty}px)` : "";
    // 凹みは、角で左辺と上辺に接する円が、角から大きくなる形（push が 1 でボタンの凹み）。行き過ぎで面が左上へずれたら、一緒にずれる
    const full = radius + NOTCH_GAP;
    const kick = Math.max(0, -(tx + ty) / 2);
    const notchRadius = full * state.push;
    const center = notchRadius - kick * state.push;
    const fillet = NOTCH_FILLET * clamp01(center / full);
    const closedNow =
      state.w === 0 && state.h === 0 && state.travel === 0 && state.push === 1 && state.heal === 0;
    // Android Chrome で面の初描画が遅れても空白にならないよう、広がり始めた次のフレームでボタンを隠す
    if (!closedNow && hideFrame === undefined) {
      hideFrame = requestAnimationFrame(() => {
        trigger.style.opacity = "0";
      });
    }
    for (const { notch, path } of notches) {
      if (closedNow) {
        path.setAttribute("d", path.dataset.final!);
        continue;
      }
      path.setAttribute(
        "d",
        healFrom && state.heal > 0
          ? healPath(healFrom, state.heal)
          : notchPath(center, notchRadius, fillet),
      );
      notch.style.opacity = "1";
    }
  };

  /** 動きを減らす設定では、動かさずに最後の姿にする */
  const jump = (to: number) => {
    state.w = state.h = state.travel = to;
    state.push = 1;
    state.heal = to;
    for (const item of items) {
      item.style.opacity = String(to);
      item.style.filter = to ? "" : `blur(${ITEM_BLUR}px)`;
    }
    icon.style.opacity = String(1 - to);
    veil.style.opacity = String(to);
  };

  /** 凹みの戻しの始まりを決める。開くときは、ボタンの凹み（今の形）の曲線をたどって本来の形へ戻し始める。閉じるときは、押し込まれていない形から始める */
  const prepareNotch = (open: boolean) => {
    if (!open) {
      state.push = 0;
      state.heal = 0;
      healFrom = null;
      return;
    }
    const full = radius + NOTCH_GAP;
    const r = full * state.push;
    healFrom = sampleCurve(notchCurve(r, r, NOTCH_FILLET * state.push));
    if (!healFrom) state.heal = 1;
  };

  /** 面（大きさ、中心、凹み）の動き */
  const animateSurface = (open: boolean, to: number, onComplete: () => void) =>
    animate(state, {
      w: { to, ease: open ? "outBack(0.9)" : closeSpring() },
      h: { to, ease: open ? "outBack(0.7)" : closeSpring() },
      // 中心は大きさより先に着く。閉じるときは、行き過ぎでボタンの位置より左上へずれて戻る
      travel: open ? { to, ease: "outCubic", duration: TRAVEL_MS } : { to, ease: closeSpring(0.4) },
      // 開くときは、凹みは本来の角の形へ滑らかに戻る。閉じるときは、面がボタンの円に近づいてから、凹みが角から戻る
      ...(open && healFrom && { heal: { to: 1, duration: HEAL_MS, ease: "inOutQuad" } }),
      push: open
        ? 1
        : [
            { to: 0, duration: PUSH_BACK_DELAY },
            { to: 1, duration: PUSH_BACK_MS, ease: "outBack(1.4)" },
          ],
      duration: open ? OPEN_MS : CLOSE_MS,
      onUpdate: draw,
      onComplete,
    });

  /** ベール、アイコン、中身の出入り */
  const animateDetails = (open: boolean, to: number) => {
    veilAnim = animate(veil, {
      opacity: to,
      duration: open ? VEIL_IN_MS : VEIL_OUT_MS,
      ease: "out(2)",
    });
    iconAnim = open
      ? animate(icon, { opacity: 0, duration: 120, ease: "out(2)" })
      : animate(icon, { opacity: [0, 1], duration: 160, delay: ICON_DELAY, ease: "out(2)" });
    itemAnim = animate(items, {
      opacity: to,
      ...(open && { filter: "blur(0px)" }),
      duration: open ? 360 : ITEM_FADE_MS,
      ease: "out(2)",
      delay: open ? stagger(ITEM_STAGGER, { start: ITEM_DELAY }) : 0,
      onComplete: () => {
        if (open) for (const item of items) item.style.filter = "";
      },
    });
  };

  const set = (open: boolean) => {
    anim?.cancel();
    itemAnim?.cancel();
    iconAnim?.cancel();
    veilAnim?.cancel();
    const to = open ? 1 : 0;
    panel.style.overflowY = "hidden";
    const done = () => {
      draw();
      if (open) panel.style.overflowY = "auto";
    };
    if (reducedMotion()) {
      jump(to);
      return done();
    }
    prepareNotch(open);
    anim = animateSurface(open, to, done);
    animateDetails(open, to);
  };

  // 開く前の姿（ボタンと同じ円。中身は見えない）
  for (const item of items) {
    item.style.opacity = "0";
    item.style.filter = `blur(${ITEM_BLUR}px)`;
  }
  draw();
  // 画面の大きさ（向き）が変わったら、面の高さを今の窓に収め直す
  const resize = new ResizeObserver(draw);
  resize.observe(popup);

  return {
    open: () => set(true),
    close: () => set(false),
    /** 動きを止める。面が残るのは閉じ終わるまでで、凹みはボタンの形に戻る */
    cancel() {
      resize.disconnect();
      anim?.cancel();
      itemAnim?.cancel();
      iconAnim?.cancel();
      veilAnim?.cancel();
      state.w = state.h = state.travel = 0;
      state.push = 1;
      state.heal = 0;
      icon.style.opacity = "";
      if (hideFrame !== undefined) cancelAnimationFrame(hideFrame);
      trigger.style.opacity = "";
      draw();
      for (const { notch } of notches) delete notch.dataset.held;
    },
  };
}
