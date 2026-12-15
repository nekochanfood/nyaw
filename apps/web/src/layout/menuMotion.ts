import { animate, spring, stagger } from "animejs";

import { cornerNotches, NOTCH_FILLET, NOTCH_GAP, notchPath } from "@/layout/CornerNotch";
import { reducedMotion } from "@/motion/reducedMotion";

/**
 * メニューの開閉。左上のボタン（閉じた姿はボタンと同じ大きさの円で、本文のカードの角へ押し込んでいる）が、同じ左上の角を保ったまま
 * 広がってメニューの面になる（面は窓の中央に開き、ボタンの中心から中央へ動きながら、中心から上下左右へ広がる）。面は本文のカードを押しのけず、カードの上に前へ出る（影を持つ）。そのため、開くときはボタンの凹み
 * （CornerNotch）が角へ引っ込み、閉じるときは、面がボタンの大きさに近づいてから、凹みが角から戻る。閉じるときの面は、ばねでボタンの
 * 大きさまで縮む。中身は、少しぼかした姿から遅れて澄んで現れる。
 * 面（data-menu-panel）は閉じた姿の大きさを CSS で持ち、中身の箱（data-menu-content）の大きさが開いた姿の大きさになる
 */
export const OPEN_MS = 560;
/*
  閉じるときは、ばね（Material の motion physics と同じく、勢いを持って縮み、ボタンの大きさで受け止められて、行き過ぎてから戻る）。
  幅と高さは同じばねで縮め、行き過ぎた分は縦横で同じ長さにする（縦に潰れた形にしない）。ばねが落ち着くまでの間（CLOSE_MS）は、面を残す
*/
const closeSpring = (bounce: number) => spring({ bounce, duration: 260 });
const CLOSE_BOUNCE = 0.3;
/** ボタンの大きさで勢いを受け止めるとき、面と凹みが左上の角へ押される距離（px）と、その時間 */
const KICK = 6;
const KICK_IN_MS = 150;
const KICK_OUT_MS = 450;
/** 凹みが引っ込む時間、閉じるときに戻り始めるまでの待ちと、戻る時間（ms） */
const PUSH_OUT_MS = 220;
const PUSH_BACK_DELAY = 130;
const PUSH_BACK_MS = 360;
export const CLOSE_MS = Math.ceil(closeSpring(CLOSE_BOUNCE).settlingDuration);
const ITEM_BLUR = 8;
const ITEM_DELAY = 120;
const ITEM_STAGGER = 28;
/** 閉じるとき、中身は縮む前にぼかさず素早く消し、アイコンは面が小さくなってから現れる（重ならないように） */
const ITEM_FADE_MS = 90;
const ICON_DELAY = 140;

const lerp = (from: number, to: number, t: number) => from + (to - from) * t;

export function menuMotion(popup: HTMLElement) {
  const panel = popup.querySelector<HTMLElement>("[data-menu-panel]")!;
  const content = panel.querySelector<HTMLElement>("[data-menu-content]")!;
  const items = [...panel.querySelectorAll<HTMLElement>("[data-menu-item]")];
  // 閉じた姿のボタンの絵（ハンバーガー）。開いている間は隠れ、縮む間に現れて戻る
  const icon = panel.querySelector<HTMLElement>("[data-menu-icon]")!;
  // 面は縮む間にボタンより小さくなったり、左上へ押されたりして、下のボタン（Trigger）がのぞくので、面が残る間はボタンを隠す
  const trigger = document.querySelector<HTMLElement>("[data-menu-trigger]");
  if (trigger) trigger.style.opacity = "0";
  const notches = cornerNotches("top-left");
  // 凹みはメニューが描く（左上のボタンの動き cornerMotion は、この間は描かない）
  for (const { notch } of notches) notch.dataset.held = "";
  // 閉じた姿はボタンの円。開いた姿の高さは、窓に収まるまでにする
  const closed = panel.offsetWidth;
  const radius = closed / 2;
  // w、h: 広がり具合（0 で閉じた姿、1 で開いた姿）、kick: 左上の角へ押された距離（px）、
  // push: 本文のカードへの押し込み（凹み）の大きさ（1 でボタンの凹み、0 で押し込まない）
  const size = { w: 0, h: 0, kick: 0, push: 1 };
  let anim: ReturnType<typeof animate> | undefined;
  let itemAnim: ReturnType<typeof animate> | undefined;
  let iconAnim: ReturnType<typeof animate> | undefined;

  const target = () => ({
    w: content.offsetWidth,
    h: Math.min(content.offsetHeight, popup.clientHeight - 2 * NOTCH_GAP),
  });

  const draw = () => {
    const to = target();
    // 縮みすぎ（ばねの行き過ぎ）は、縦横を同じ px だけにする（縦に潰れた形にしない）
    const dip = (Math.min(size.w, 0) * (to.w - closed) + Math.min(size.h, 0) * (to.h - closed)) / 2;
    const w = lerp(closed, to.w, Math.max(size.w, 0)) + dip;
    const h = lerp(closed, to.h, Math.max(size.h, 0)) + dip;
    panel.style.width = `${w}px`;
    panel.style.height = `${h}px`;
    const kick = size.kick;
    // 面の中心は、ボタンの中心から窓の中央へ、広がると一緒に動く（面は窓の中央に開く）。広がる間は、中心から上下左右へ広がって見える
    const travel = Math.min(Math.max((size.w + size.h) / 2, 0), 1);
    const cx = lerp(NOTCH_GAP + closed / 2, popup.clientWidth / 2, travel);
    const cy = lerp(NOTCH_GAP + closed / 2, popup.clientHeight / 2, travel);
    panel.style.transform = `translate(${cx - w / 2 - NOTCH_GAP - kick}px, ${cy - h / 2 - NOTCH_GAP - kick}px)`;
    const closedNow = size.w === 0 && size.h === 0 && kick === 0 && size.push === 1;
    // 面が前に出ている間は、ボタンの凹みを引っ込める（本文のカードを押しのけない）。影は、前に出るにつれて濃くなる
    const open = Math.min(Math.max((size.w + size.h) / 2, 0), 1);
    panel.style.boxShadow = open
      ? `0 ${12 * open}px ${36 * open}px rgba(0,0,0,${0.32 * open}), 0 2px ${8 * open}px rgba(0,0,0,${0.22 * open})`
      : "";
    // 凹みは、角で左辺と上辺に接する円が、角から大きくなる形（push が 1 でボタンの凹み）
    const notchRadius = (radius + NOTCH_GAP) * size.push;
    const center = notchRadius - kick * size.push;
    const fillet = NOTCH_FILLET * Math.min(Math.max(center / (radius + NOTCH_GAP), 0), 1);
    for (const { notch, path } of notches) {
      if (closedNow) {
        path.setAttribute("d", path.dataset.final!);
        continue;
      }
      path.setAttribute("d", notchPath(center, notchRadius, fillet));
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
      size.w = size.h = to;
      size.kick = 0;
      size.push = 1 - to;
      for (const item of items) item.style.opacity = String(to);
      icon.style.opacity = String(1 - to);
      return done();
    }
    anim = animate(size, {
      w: { to, ease: open ? "outBack(0.9)" : closeSpring(CLOSE_BOUNCE) },
      h: { to, ease: open ? "outBack(0.7)" : closeSpring(CLOSE_BOUNCE) },
      // 閉じて勢いを受け止めるとき、左上の角へ少し押され、ばねで戻る
      ...(!open && {
        kick: [
          { to: KICK, duration: KICK_IN_MS, ease: "out(3)" },
          { to: 0, duration: KICK_OUT_MS, ease: closeSpring(0.4) },
        ],
      }),
      // 開くときは、凹みがすぐ角へ引っ込む。閉じるときは、面がボタンの大きさに近づいてから、凹みが角から戻る
      push: open
        ? { to: 0, duration: PUSH_OUT_MS, ease: "out(3)" }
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
      : animate(icon, {
          opacity: [0, 1],
          duration: 160,
          delay: ICON_DELAY,
          ease: "out(2)",
        });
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
      icon.style.opacity = "";
      if (trigger) trigger.style.opacity = "";
      for (const { notch } of notches) delete notch.dataset.held;
      size.w = size.h = size.kick = 0;
      size.push = 1;
      draw();
    },
  };
}
