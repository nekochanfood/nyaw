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
 * 面は本文のカードを押しのけず、カードの上に前へ出る（影を持つ）。ボタンが前に出たら、押し込んでいた凹み（CornerNotch）は、
 * 縮めも薄れさせもせず、曲線の各点を窓の本来の角の丸み（外枠の内側の角）の点へ向かって毎フレーム計算し直して、滑らかに本来の形へ戻す。
 * 閉じるときは、面がボタンの円に近づいてから、凹みが角から押し込まれるように戻る。
 * 閉じるときは、ばね（Material の motion physics と同じく、勢いを持って縮み、ボタンで受け止められて、行き過ぎてから戻る）。
 * 行き過ぎで面が左上へずれるとき、凹みも一緒にずれる。ばねが落ち着くまでの間（CLOSE_MS）は、面を残す。
 * 面（data-menu-panel）は左上をボタンの左上に合わせて置き、中身の箱（data-menu-content）の大きさが開いた姿の大きさになる
 */
export const OPEN_MS = 560;
/** 開くときの動き全体の曲線（行き過ぎない。大きさ、中心の移動、凹みの復元はすべてこの 1 つの進み具合から決める） */
const OPEN_EASE = "cubicBezier(0.16, 1, 0.3, 1)";
/** 開くとき、中心が着く進み具合（大きさより先に着く） */
const TRAVEL_END = 0.7;
const closeSpring = (bounce = 0.3) => spring({ bounce, duration: 260 });
export const CLOSE_MS = Math.ceil(closeSpring().settlingDuration);
/** 閉じるときに凹みが戻り始めるまでの待ちと、戻る時間（ms） */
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

const lerp = (from: number, to: number, t: number) => from + (to - from) * t;
const clamp01 = (t: number) => Math.min(Math.max(t, 0), 1);
const easeOut = (t: number) => 1 - (1 - t) ** 3;

export function menuMotion(popup: HTMLElement) {
  const panel = popup.querySelector<HTMLElement>("[data-menu-panel]")!;
  const content = panel.querySelector<HTMLElement>("[data-menu-content]")!;
  const items = [...panel.querySelectorAll<HTMLElement>("[data-menu-item]")];
  // 閉じた姿のボタンの絵（ハンバーガー）。面の中心にあり、開くとすぐ消え、縮む間に現れて戻る
  const icon = panel.querySelector<HTMLElement>("[data-menu-icon]")!;
  // 面は縮む間にボタンより小さくなったり、左上へずれたりして、下のボタン（Trigger）がのぞくので、面が残る間はボタンを隠す
  const trigger = document.querySelector<HTMLElement>("[data-menu-trigger]")!;
  trigger.style.opacity = "0";
  const notches = cornerNotches("top-left");
  // 凹みはメニューが描く（左上のボタンの動き cornerMotion は、この間は描かない）
  for (const { notch } of notches) notch.dataset.held = "";
  const closed = trigger.offsetWidth;
  const radius = closed / 2;
  // p: 開き具合（0 でボタンの円、1 で開いた姿。閉じるときのばねの行き過ぎで負になる）。大きさ、中心の移動、凹みの復元は、
  // すべてこの 1 つの進み具合から決める（曲線も長さも 1 つなので、終わりがそろう）。
  // push: 閉じるときの、本文のカードへの押し込み（凹み）の大きさ（1 でボタンの凹み、0 で押し込まない）
  const state = { p: 0, push: 1 };
  // 開いている間は、凹みを p に合わせて本来の角の形へ戻す
  let healing = false;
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
    const dip = (Math.min(state.p, 0) * (width - closed + height - closed)) / 2;
    const w = lerp(closed, width, Math.max(state.p, 0)) + dip;
    const h = lerp(closed, height, Math.max(state.p, 0)) + dip;
    // 中心は大きさより先に着く。閉じるときの行き過ぎでは、ボタンの位置より左上へずれる
    const travel = state.p < 0 ? state.p * 0.6 : easeOut(clamp01(state.p / TRAVEL_END));
    // 面の中心を、ボタンの中心から開いた姿の中心へ動かす。左上は、窓の角から空き NOTCH_GAP の所が元の位置
    const cx = lerp(NOTCH_GAP + radius, NOTCH_GAP + width / 2, travel);
    const cy = lerp(NOTCH_GAP + radius, NOTCH_GAP + height / 2, travel);
    const tx = cx - w / 2 - NOTCH_GAP;
    const ty = cy - h / 2 - NOTCH_GAP;
    const grown = clamp01(state.p);
    panel.style.width = `${w}px`;
    panel.style.height = `${h}px`;
    // 角の丸みは、丸いかたまり（短い辺の半分）から、開いた姿の丸み（ボタンの半径）へ変わる
    panel.style.borderRadius = `${Math.min(lerp(Math.min(w, h) / 2, radius, grown), w / 2, h / 2)}px`;
    panel.style.transform = `translate(${tx}px, ${ty}px)`;
    // 中身は開いた姿の位置に置いたまま、面がその上を動く
    content.style.transform = tx || ty ? `translate(${-tx}px, ${-ty}px)` : "";
    // 影は、前に出るにつれて濃くなる
    panel.style.boxShadow = grown
      ? `0 ${12 * grown}px ${36 * grown}px rgba(0,0,0,${0.32 * grown}), 0 2px ${8 * grown}px rgba(0,0,0,${0.22 * grown})`
      : "";
    // 凹みは、角で左辺と上辺に接する円が、角から大きくなる形（push が 1 でボタンの凹み）。行き過ぎで面が左上へずれたら、一緒にずれる
    const full = radius + NOTCH_GAP;
    const kick = Math.max(0, -(tx + ty) / 2);
    const notchRadius = full * state.push;
    const center = notchRadius - kick * state.push;
    const fillet = NOTCH_FILLET * clamp01(center / full);
    const closedNow = state.p === 0 && state.push === 1 && !healing;
    for (const { notch, path } of notches) {
      if (closedNow) {
        path.setAttribute("d", path.dataset.final!);
        continue;
      }
      path.setAttribute(
        "d",
        healing && healFrom
          ? healPath(healFrom, clamp01(state.p))
          : notchPath(center, notchRadius, fillet),
      );
      notch.style.opacity = "1";
    }
  };

  const set = (open: boolean) => {
    anim?.cancel();
    itemAnim?.cancel();
    iconAnim?.cancel();
    const to = open ? 1 : 0;
    panel.style.overflowY = "hidden";
    const done = () => {
      draw();
      if (open) panel.style.overflowY = "auto";
    };
    if (reducedMotion()) {
      state.p = to;
      state.push = 1;
      healing = open;
      for (const item of items) item.style.opacity = String(to);
      icon.style.opacity = String(1 - to);
      return done();
    }
    // 閉じるときは、凹みを押し込まれていない形から始める
    if (open) {
      // ボタンの凹み（今の形）の曲線をたどって、本来の形へ戻し始める
      const full = radius + NOTCH_GAP;
      const r = full * state.push;
      healFrom = sampleCurve(notchCurve(r, r, NOTCH_FILLET * state.push));
      healing = !!healFrom;
    } else {
      state.push = 0;
      healing = false;
      healFrom = null;
    }
    anim = animate(state, {
      p: { to, ease: open ? OPEN_EASE : closeSpring() },
      // 閉じるときは、面がボタンの円に近づいてから、凹みが角から押し込まれるように戻る
      push: open
        ? 1
        : [
            { to: 0, duration: PUSH_BACK_DELAY },
            { to: 1, duration: PUSH_BACK_MS, ease: "outBack(1.4)" },
          ],
      duration: open ? OPEN_MS : CLOSE_MS,
      onUpdate: draw,
      onComplete: done,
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
      iconAnim?.cancel();
      state.p = 0;
      state.push = 1;
      healing = false;
      icon.style.opacity = "";
      trigger.style.opacity = "";
      draw();
      for (const { notch } of notches) delete notch.dataset.held;
    },
  };
}
