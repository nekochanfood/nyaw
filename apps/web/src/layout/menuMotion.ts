import { animate, spring, stagger } from "animejs";

import {
  cornerNotches,
  NOTCH_FILLET,
  NOTCH_GAP,
  notchCurve,
  notchExtend,
  type NotchCorner,
  rowNotchPath,
} from "@/layout/CornerNotch";
import { SCALE, SHIFT } from "@/layout/cornerMotion";
import { reducedMotion } from "@/motion/reducedMotion";

/**
 * 角のボタンから広がるメニューの開閉（CornerMenu）。左上のメニューとページ一覧、右上の見出し一覧で使う。ボタンが
 * メニューの面へ変形する。ボタンの円は、メニューが現れる位置の中央へ移動しながら拡大して
 * 角丸の矩形になる。移動の中心はサイズより先に着き、途中は丸い形状が中央へ向かいながら広がる（四辺のどれも角に張り付かない）。
 * コンテンツは開いた状態の位置に置いたまま、面がその上を移動して見せる（面の移動と逆向きに動かす）。少しぼかした状態から遅れて鮮明に現れる。
 * 面は本文カードを押しのけず、カードの上に前へ出る（影は持たない。背後はベールで暗くする）。ボタンが前に出たら、押し込んでいたノッチ（CornerNotch）は、
 * 縮めも薄れさせもせず、曲線の各点をカード本来の角の丸み（外枠の内側の角）の点へ向かって毎フレーム再計算し、滑らかに本来の形へ戻す。
 * 閉じるときは、面がボタンの円に近づいてから、ノッチが角から押し込まれるように戻る。
 * 閉じるときはばね（Material の motion physics と同じく、勢いを持って縮み、ボタンで受け止められて、行き過ぎてから戻る）。
 * 行き過ぎで面が左上へずれるとき、ノッチも一緒にずれる。ばねが収束するまでの間（CLOSE_MS）は面を残す。
 * 面（data-menu-panel）は角のボタンの位置に配置し、コンテンツのコンテナ（data-menu-content）のサイズが開いた状態のサイズになる。
 * 座標は角からの距離で考え、右上の角では左右を反転する
 */
/** 中心が着くまでの時間。サイズ（OPEN_MS）より先に着くよう、OPEN_MS の7割弱にする */
export const TRAVEL_MS = 270;
const closeSpring = (bounce = 0.3) => spring({ bounce, duration: 260 });
export const CLOSE_MS = Math.ceil(closeSpring().settlingDuration);
/** 開くときの時間は、閉じるときの見た目の時間（ばねの動きが見えなくなるまで。約400ms）に揃える。CLOSE_MS は末尾の細かい揺れまで含む */
export const OPEN_MS = 400;
/** 凹みが本来の形へ戻る時間、閉じるときに凹みが戻り始めるまでの待ちと、戻る時間（ms） */
const HEAL_MS = 200;
/** 凹みの曲線をたどる点の数 */
const CURVE_POINTS = 48;
const PUSH_BACK_DELAY = 130;
const PUSH_BACK_MS = 360;
/** 並びのほかのボタンが、開くときに出ていく時間と、閉じるときに戻り始めるまでの待ち（ms）。戻り終わりは、面が消える時（CLOSE_MS）に合わせる */
const OTHERS_OUT_MS = 260;
const OTHERS_DELAY = 200;
const ITEM_BLUR = 8;
const ITEM_DELAY = 120;
const ITEM_STAGGER = 28;
/** 閉じるとき、コンテンツは縮む前にぼかさず素早く消し、アイコンは面が小さくなってから現れる（重ならないように） */
const ITEM_FADE_MS = 90;
const ICON_DELAY = 140;
/** 背後のベールが出る時間と、消える時間（ms） */
const VEIL_IN_MS = 320;
const VEIL_OUT_MS = 280;

const lerp = (from: number, to: number, t: number) => from + (to - from) * t;
const clamp01 = (t: number) => Math.min(Math.max(t, 0), 1);

/** タッチ端末では項目ごとのぼかしの合成を省き、順にフェードする */
export const canBlur = () => !window.matchMedia("(pointer: coarse)").matches;

/** 開く前の項目の姿（見えない） */
export function hideItems(items: HTMLElement[], blur: boolean) {
  for (const item of items) {
    item.style.opacity = "0";
    item.style.filter = blur ? `blur(${ITEM_BLUR}px)` : "";
  }
}

/** ボタンの子要素（アイコンや文字）は、開くとすぐ消え、閉じるときは面が小さくなってから現れる */
export const fadeFace = (face: HTMLElement, open: boolean) =>
  open
    ? animate(face, { opacity: 0, duration: 120, ease: "out(2)" })
    : animate(face, { opacity: [0, 1], duration: 160, delay: ICON_DELAY, ease: "out(2)" });

/** 項目は、開くと `from` の側から順に鮮明に現れ、閉じると素早く消える */
export const fadeItems = (
  items: HTMLElement[],
  open: boolean,
  blur: boolean,
  from: "first" | "last" = "first",
) =>
  animate(items, {
    opacity: open ? 1 : 0,
    ...(open && blur && { filter: "blur(0px)" }),
    duration: open ? 360 : ITEM_FADE_MS,
    ease: "out(2)",
    delay: open ? stagger(ITEM_STAGGER, { start: ITEM_DELAY, from }) : 0,
    onComplete: () => {
      if (open) for (const item of items) item.style.filter = "";
    },
  });

export type MenuCorner = Exclude<NotchCorner, "bottom-right">;

type MenuOptions = {
  corner: MenuCorner;
  /** 広がるボタン */
  trigger: HTMLElement;
  /** 角から数えたボタンの順番 */
  index: number;
  /** コンテンツをぼかした状態から表示するか */
  blur: boolean;
};

/**
 * ノッチの曲線の点 `from`（円1つ分）を、カード本来の角（半径 `corner` の1/4円）の同じ割合の点へ、`heal` だけ寄せた点。
 * 横に長いノッチ（`extend`）では、円の下端で曲線を2つに分け、間の直線だけを縮める。両端の曲線は長さによらず同じ形になる
 */
export function healPoints(from: number[][], corner: number, heal: number, extend = 0) {
  const last = from.length - 1;
  const bottom = from.reduce(
    (low, [, y], i) => (i > last / 4 && y! > from[low]![1]! ? i : low),
    Math.ceil(last / 4),
  );
  const line = extend * (1 - heal);
  return from.map(([x, y], i) => {
    const phi = (i / last) * (Math.PI / 2);
    return [
      lerp(x!, corner * (1 - Math.cos(phi)), heal) + (i > bottom ? line : 0),
      lerp(y!, corner * (1 - Math.sin(phi)), heal),
    ];
  });
}

let lastId = 0;

export function menuMotion(
  popup: HTMLElement,
  { corner: at, trigger, index, blur: allowBlur }: MenuOptions,
) {
  const blur = allowBlur && canBlur();
  const right = at === "top-right";
  const panel = popup.querySelector<HTMLElement>("[data-menu-panel]")!;
  const content = panel.querySelector<HTMLElement>("[data-menu-content]")!;
  const currentItems = () => [...panel.querySelectorAll<HTMLElement>("[data-menu-item]")];
  // 閉じた状態のボタンアイコン画像（ハンバーガー）。面の中心にあり、開くとすぐ消え、縮む間に現れて戻る
  const icon = panel.querySelector<HTMLElement>("[data-menu-icon]")!;
  // 背後の画面全体のベール。メニューが出ている間、背後を暗くしてメニューに目を向けさせる
  const veil = popup.parentElement!.querySelector<HTMLElement>("[data-menu-veil]")!;
  veil.style.opacity = "0";
  let veilAnim: ReturnType<typeof animate> | undefined;
  let hideFrame: number | undefined;
  // 同じ凹みに並ぶほかのボタン。開くと凹みの外へ出ていき、閉じると登場と同じ動きで戻る
  // 開いている間に画面の幅が変わると増減するので、そのつど読む
  const row = trigger.closest<HTMLElement>("[data-corner]")!;
  const buttons = () => [...row.querySelectorAll<HTMLElement>("button")];
  const notches = cornerNotches(at);
  // 凹みはメニューが描く（角のボタンの動き cornerMotion は、この間は描かない）。閉じ終わる前に同じ角の別のメニューが
  // 開いたら、凹みは後に開いたメニューに渡す
  const id = String(++lastId);
  const hold = () => {
    for (const { notch } of notches) notch.dataset.held = id;
    // 先のメニューが、戻す途中で解放したボタンの位置を引き継がない
    trigger.style.transform = "";
  };
  hold();
  // ボタンの半径。画面の幅で変わるので、そのつど読む
  const buttonRadius = () => trigger.offsetHeight / 2;
  // 凹みの長さ。開いている間に並びやボタンの幅が変わっても合うよう、そのつど読む
  const extend = () => (notches[0] ? notchExtend(notches[0].notch) : 0);
  // w、h: サイズの広がり具合（0でボタンの円、1で開いた状態）、travel: 中心の移動（0でボタンの中心、1で開いた状態の中心）、
  // push: 本文カードへの押し込み（ノッチ）の大きさ（1でボタンのノッチ、0で押し込まない）、
  // others: 並びのほかのボタンが出ている度合い（0でノッチの外、1で定位置）、
  // heal: ノッチが本来の角の形へ戻った度合い（0でボタンのノッチ、1で戻りきった）
  const state = { w: 0, h: 0, travel: 0, push: 1, heal: 0, others: 1 };
  const band = document.querySelector<HTMLElement>("[data-frame-band]");
  const corner = band ? parseFloat(getComputedStyle(band).borderTopLeftRadius) || 0 : 0;
  let healFrom: number[][] | null = null;
  let anim: ReturnType<typeof animate> | undefined;
  let itemAnim: ReturnType<typeof animate> | undefined;
  let iconAnim: ReturnType<typeof animate> | undefined;

  const healPath = (from: number[][], heal: number) => {
    if (heal >= 1) return "";
    const points = healPoints(from, corner, heal, extend());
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

  /** 角のボタンは角の外へ小さくなりながら、並びのボタンは上辺の外へ出す（cornerMotion、RowButton と同じ） */
  const drawOthers = (row: HTMLElement[], size: number) => {
    const away = 1 - state.others;
    for (const other of row) {
      if (other === trigger) continue;
      const corner = SHIFT * away;
      other.style.transform =
        away === 0
          ? ""
          : other === row[0]
            ? `translate(${right ? corner : -corner}px, ${-corner}px) scale(${Math.max(1 - (1 - SCALE) * away, 0)})`
            : `translateY(${-away * (size + 2 * NOTCH_GAP)}px)`;
    }
  };

  // 開閉の開始時とサイズ変更時だけ測り、描画の途中で同期レイアウトを起こさない
  const measure = () => ({
    width: content.offsetWidth,
    height: Math.min(content.offsetHeight, popup.clientHeight - 2 * NOTCH_GAP),
    closedW: trigger.offsetWidth,
    closedH: trigger.offsetHeight,
    scroll: panel.scrollTop,
  });
  let bounds = measure();
  /** 面、ハンバーガーアイコン、コンテンツを配置し、面のオフセット（tx、ty）を返す */
  const drawSurface = () => {
    const { width, height, closedW, closedH, scroll } = bounds;
    const radius = closedH / 2;
    const closedX = index * (closedH + NOTCH_GAP);
    // 縮みすぎ（ばねの行き過ぎ）は、縦横を同じ px だけにする（縦に潰れた形にしない）
    const dip =
      (Math.min(state.w, 0) * (width - closedW) + Math.min(state.h, 0) * (height - closedH)) / 2;
    const w = lerp(closedW, width, Math.max(state.w, 0)) + dip;
    const h = lerp(closedH, height, Math.max(state.h, 0)) + dip;
    // 面の中心を、ボタンの中心から開いた状態の中心へ動かす。左上は本文カードの角から余白 NOTCH_GAP の位置が元の位置
    const cx = lerp(NOTCH_GAP + closedX + closedW / 2, NOTCH_GAP + width / 2, state.travel);
    const cy = lerp(NOTCH_GAP + radius, NOTCH_GAP + height / 2, state.travel);
    const tx = cx - w / 2 - NOTCH_GAP;
    const ty = cy - h / 2 - NOTCH_GAP;
    const grown = clamp01((state.w + state.h) / 2);
    const round = Math.min(lerp(Math.min(w, h) / 2, radius, grown), w / 2, h / 2);
    // 面は overflow と border-radius で切り抜く。clip-path を毎フレーム変えると、Android Chrome ではマスクの
    // ラスタライズが描画に間に合わず、面全体が1フレーム消える（背景の円など、常に動くアニメーションがあるページ）
    panel.style.width = `${w}px`;
    panel.style.height = `${h}px`;
    panel.style.borderRadius = `${round}px`;
    panel.style.transform = `translate(${right ? -tx : tx}px, ${ty}px)`;
    // offsetWidth は端数を丸めるため、中の文字が省略されないよう1px 足す
    icon.style.width = `${closedW + 1}px`;
    icon.style.height = `${closedH}px`;
    // スクロールしていても面の中心に置く
    icon.style.transform = `translateY(${scroll}px)`;
    // コンテンツは開いた状態の位置に置いたまま、面がその上を動く
    const shift = right ? tx + w - width : -tx;
    content.style.transform = shift || ty ? `translate(${shift}px, ${-ty}px)` : "";
    return { tx, ty };
  };

  /** 戻しの途中の凹み。押し込まれる前に開き直すと、たどる曲線がなく（healFrom が null）、はじめから戻りきっている */
  const healed = () => (healFrom ? healPath(healFrom, state.heal) : "");

  /** 閉じた姿のまま止まっているか */
  const isClosed = () =>
    state.others === 1 &&
    state.w === 0 &&
    state.h === 0 &&
    state.travel === 0 &&
    state.push === 1 &&
    state.heal === 0;

  /** 凹みと、並びのほかのボタンを描く。面のずれ（tx、ty）は、受け止めるときに凹みも一緒にずらすのに使う */
  const drawNotches = ({ tx, ty }: { tx: number; ty: number }) => {
    const { closedH } = bounds;
    const radius = closedH / 2;
    // ノッチは、角で左辺と上辺に接する円が角から大きくなる形（push が1でボタンのノッチ）。行き過ぎで面が左上へずれたら一緒にずれる
    const full = radius + NOTCH_GAP;
    const kick = Math.max(0, -(tx + ty) / 2);
    const notchRadius = full * state.push;
    const center = notchRadius - kick * state.push;
    const fillet = NOTCH_FILLET * clamp01(center / full);
    const inRow = buttons();
    // 最後のボタンが戻る間は、凹みもそのボタンと一緒に降ろす
    const lower = inRow.at(-1) === trigger ? 1 : Math.max(state.others, 0);
    // 並びのボタンも、凹みを持っているメニューだけが動かす
    if (!notches[0] || notches[0].notch.dataset.held === id) drawOthers(inRow, closedH);
    const closedNow = isClosed();
    // Android Chrome で面の初描画が遅れても空白にならないよう、広がり始めた次のフレームでボタンを隠す
    if (!closedNow && hideFrame === undefined) {
      hideFrame = requestAnimationFrame(() => {
        trigger.style.opacity = "0";
      });
    }
    for (const { notch, path } of notches) {
      if (notch.dataset.held !== id) continue;
      if (state.heal === 1 && path.getAttribute("d") === "") continue;
      if (closedNow) {
        path.setAttribute("d", path.dataset.final!);
        continue;
      }
      path.setAttribute(
        "d",
        state.heal > 0
          ? healed()
          : rowNotchPath(notch, center, notchRadius, fillet, clamp01(state.push), 0, lower),
      );
      notch.style.opacity = "1";
    }
  };

  const draw = () => drawNotches(drawSurface());
  /**
   * 描画したうえで、高さを反映した後のスクロール量でアイコンを配置し直す（コンテナの高さが変わるとスクロール量が狭まることがある）。
   * 開閉の始めとサイズ変更時だけ使い、毎フレームは読まない
   */
  const drawRescrolled = () => {
    draw();
    if (panel.scrollTop === bounds.scroll) return;
    bounds.scroll = panel.scrollTop;
    draw();
  };

  /** 動きを減らす設定では、動かさずに最後の姿にする */
  const jump = (to: number) => {
    state.w = state.h = state.travel = to;
    state.push = 1;
    state.heal = to;
    for (const item of currentItems()) {
      item.style.opacity = String(to);
      item.style.filter = "";
    }
    icon.style.opacity = String(1 - to);
    state.others = 1 - to;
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
    const full = buttonRadius() + NOTCH_GAP;
    const r = full * state.push;
    healFrom = sampleCurve(notchCurve(r, r, NOTCH_FILLET * state.push));
    if (!healFrom) state.heal = 1;
  };

  /** 面（大きさ、中心、凹み）の動き */
  const animateSurface = (open: boolean, to: number, onComplete: () => void) =>
    animate(state, {
      others: {
        to: 1 - to,
        duration: open ? OTHERS_OUT_MS : CLOSE_MS - OTHERS_DELAY,
        delay: open ? 0 : OTHERS_DELAY,
        ease: open ? "inCubic" : "outBack(1.4)",
      },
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

  /** ベール、アイコン、コンテンツのアニメーション */
  const animateDetails = (open: boolean, to: number) => {
    veilAnim = animate(veil, {
      opacity: to,
      duration: open ? VEIL_IN_MS : VEIL_OUT_MS,
      ease: "out(2)",
    });
    iconAnim = fadeFace(icon, open);
    itemAnim = fadeItems(currentItems(), open, blur);
  };

  const set = (open: boolean) => {
    bounds = measure();
    if (open) hold();
    anim?.cancel();
    itemAnim?.cancel();
    iconAnim?.cancel();
    veilAnim?.cancel();
    const to = open ? 1 : 0;
    panel.style.overflowY = "hidden";
    drawRescrolled();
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

  // 開く前の状態（ボタンと同じ円。コンテンツは見えない）
  hideItems(currentItems(), blur);
  draw();
  // 画面サイズ（向き）が変わったら、面の高さを現在のビューポートに収め直す。コンテンツの高さ（折りたたみ）が変わったときも同じ
  const resize = new ResizeObserver(() => {
    bounds = measure();
    drawRescrolled();
  });
  resize.observe(popup);
  resize.observe(content);
  resize.observe(trigger);
  const added = new MutationObserver(draw);
  added.observe(row, { childList: true, subtree: true });

  return {
    open: () => set(true),
    close: () => set(false),
    /** 動きを止める。面が残るのは閉じ終わるまでで、凹みはボタンの形に戻る */
    cancel() {
      resize.disconnect();
      added.disconnect();
      anim?.cancel();
      itemAnim?.cancel();
      iconAnim?.cancel();
      veilAnim?.cancel();
      state.w = state.h = state.travel = 0;
      state.push = state.others = 1;
      state.heal = 0;
      icon.style.opacity = "";
      if (hideFrame !== undefined) cancelAnimationFrame(hideFrame);
      trigger.style.opacity = "";
      draw();
      for (const { notch } of notches) if (notch.dataset.held === id) delete notch.dataset.held;
    },
  };
}
