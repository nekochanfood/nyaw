import { animate, spring } from "animejs";

import { canBlur, fadeFace, fadeItems, hideItems, OPEN_MS } from "@/layout/menuMotion";
import type { MenuMotion } from "@/layout/useMenuMotion";
import { reducedMotion } from "@/motion/reducedMotion";

/**
 * 本文の中のボタンから広がるメニューの開閉（MorphMenu）。ボタンがその場で伸び縮みして、メニューの面へ変形する。
 * 伸びるときは少し伸びすぎてから収束し、縮むときは少しつぶれてから戻る。面が進んだ分だけ、上下の要素を押し出す。
 * ラベルと項目の現れ方は、角のメニュー（menuMotion）と同じにする
 */
/** 面を広げる軸。ボタンと面の大きさに対する割合（0で左上、1で右下） */
export const CENTER = 0.5;
export const CORNER = 1;
/** 画面の端との余白（px）。画面を囲む帯の内側に収まる量 */
export const EDGE = 12;

const openSpring = spring({ bounce: 0.4, duration: 300 });
const closeSpring = spring({ bounce: 0.4, duration: 260 });
/** 幅が変わり終わるまでの時間（ms） */
const WIDTH_MS = 270;
/** 閉じるときにつぶれる量の上限（ボタンの高さに対する割合）。ラベルのアイコンが切れない範囲にする */
const MAX_SQUASH = 0.25;
/** 右下が軸のとき、変形の反動で下端と右端がふくらむ量（px） */
const RECOIL = 10;
/** 右端の反動を、下端より遅らせる時間（ms）。揺れが下から右へ伝わって見えるようにする */
const RIGHT_LAG = 40;
/** 閉じ始めてから、面がボタンの大きさまで縮んで着地するまでの時間（ms） */
const LAND_MS = 100;
/** ラベルと項目が、面の中心の移動についていく割合 */
const FOLLOW = 0.5;

const lerp = (from: number, to: number, t: number) => from + (to - from) * t;

type Rect = { left: number; top: number; width: number; height: number };

/**
 * ボタン `from` から開いた面（左上が原点の `to`）へ、`anchor` の位置を保って伸びる途中の面。`w`、`h` は伸び具合（0でボタン、1で開いた状態）、
 * `right`、`bottom` は反動で外へふくらむ量（px）。伸びすぎた分は細く、つぶれた分は太くする（軸によらず、左右の端を同じ量だけ動かす）
 */
export function stretchBox(
  { w, h, right, bottom }: { w: number; h: number; right: number; bottom: number },
  from: Rect,
  to: Pick<Rect, "width" | "height">,
  anchor: number,
): Rect & { round: number } {
  const limit = (MAX_SQUASH * from.height) / Math.max(to.height - from.height, 1);
  // つぶれるほど硬くなり、上限を越えない
  const rise = h < 0 ? -limit * (1 - Math.exp(h / limit)) : h;
  const height = lerp(from.height, to.height, rise);
  const over = rise < 0 ? height - from.height : rise > 1 ? height - to.height : 0;
  const width = lerp(from.width, to.width, w);
  // 画面の端に合わせて面がずれたときは、軸も開いた位置へ移す
  const x = lerp(from.left + anchor * from.width, anchor * to.width, w);
  const y = lerp(from.top + anchor * from.height, anchor * to.height, rise);
  return {
    left: x - anchor * width + over / 2,
    top: y - anchor * height,
    width: width - over + right,
    height: height + bottom,
    // 角の丸みは、ボタンの半円のまま変えない
    round: Math.min(from.height, height + bottom) / 2,
  };
}

/**
 * 面が広がるときに押し出す要素と、押し出す前の位置。同じ `MorphGroup` のもう一方のボタンと、ボタンの上下にある `data-morph-push` の要素
 * （左右に離れているものは除く）
 */
function pushedBy(trigger: HTMLElement) {
  const button = trigger.getBoundingClientRect();
  const around = "[data-morph-group] :is(a, button), [data-morph-push]";
  return [...document.querySelectorAll<HTMLElement>(around)]
    .filter((el) => el !== trigger)
    .map((el) => {
      const rect = el.getBoundingClientRect();
      return { el, rect, above: rect.top < button.top };
    })
    .filter(({ rect }) => rect.left < button.right && rect.right > button.left);
}

/** 面（data-morph-panel）を、ボタンの位置と大きさから、ポップアップの枠いっぱいまで伸び縮みさせる */
export function morphMotion(popup: HTMLElement, trigger: HTMLElement, anchor: number): MenuMotion {
  const blur = canBlur();
  const panel = popup.querySelector<HTMLElement>("[data-morph-panel]")!;
  const face = panel.querySelector<HTMLElement>("[data-morph-face]")!;
  const content = panel.querySelector<HTMLElement>("[data-morph-content]")!;
  const items = [...content.querySelectorAll<HTMLElement>("[data-menu-item]")];
  const pushed = pushedBy(trigger);
  const listening = new AbortController();
  // リンクを押した時点でメニューが閉じ、リンクは元の位置へ動き出す。離したときもクリックになるよう、ポインターを捕まえる（タッチは最初から捕まる）
  const capture = (e: PointerEvent) => {
    if (e.pointerType !== "touch")
      (e.target as Element).closest("a")?.setPointerCapture(e.pointerId);
  };
  for (const { el } of pushed) {
    el.addEventListener("pointerdown", capture, { signal: listening.signal });
  }
  const state = { w: 0, h: 0, right: 0, bottom: 0 };
  let anims: ReturnType<typeof animate>[] = [];
  let hideFrame: number | undefined;
  let guard: number | undefined;

  // 開閉の開始時とサイズ変更時だけ測り、描画の途中で同期レイアウトを起こさない
  const measure = () => {
    popup.style.width = `${content.offsetWidth}px`;
    popup.style.height = `${content.offsetHeight}px`;
    const from = trigger.getBoundingClientRect();
    const to = popup.getBoundingClientRect();
    return {
      from: {
        left: from.left - to.left,
        top: from.top - to.top,
        width: from.width,
        height: from.height,
      },
      to: { width: to.width, height: to.height },
      scroll: panel.scrollTop,
    };
  };
  let bounds = measure();
  const surface = getComputedStyle(panel).backgroundColor;

  /** 周りの要素を、向かい合う面の端が進んだ分だけ動かす。消すものは、押し出しが終わる前に見えなくする */
  const drawPushed = (top: number, bottom: number) => {
    const { from, to } = bounds;
    const fromBottom = from.top + from.height;
    for (const { el, rect, above } of pushed) {
      const push = above ? from.top - top : bottom - fromBottom;
      const full = above ? from.top : to.height - fromBottom;
      const out = above ? rect.top - full < EDGE : rect.bottom + full > window.innerHeight - EDGE;
      // 面が進まない側の要素は、反動で揺れるだけで消さない。もう一方のボタンは、押し出しても見せておく
      const gone = full > RECOIL && out && el.hasAttribute("data-morph-push");
      el.style.transform = `translateY(${above ? -push : push}px)`;
      el.style.opacity = gone ? String(Math.min(Math.max(1 - push / (0.8 * full), 0), 1)) : "";
      el.style.pointerEvents = gone ? "none" : "";
    }
  };

  const draw = () => {
    const { from, to, scroll } = bounds;
    const { left, top, width, height, round } = stretchBox(state, from, to, anchor);
    panel.style.width = `${width}px`;
    panel.style.height = `${height}px`;
    panel.style.borderRadius = `${round}px`;
    panel.style.transform = `translate(${left}px, ${top}px)`;
    const center = top + height / 2;
    const faceCenter = lerp(from.top + from.height / 2, center, FOLLOW);
    // 幅は、端数の丸めで文字が折り返さないよう1px 足す
    face.style.width = `${from.width + 1}px`;
    face.style.transform = `translateY(${faceCenter - from.height / 2 - top + scroll}px)`;
    const shiftX = (left + width / 2 - to.width / 2) * FOLLOW;
    const shiftY = (center - to.height / 2) * FOLLOW;
    content.style.transform = `translate(${shiftX - left}px, ${shiftY - top}px)`;
    drawPushed(top, top + height);
  };

  /** 外へふくらんで戻る動き。中央が軸のときは、四辺とも動くので付けない */
  const recoil = (delay: number) => [
    { to: anchor === CORNER ? RECOIL : 0, duration: 90, delay, ease: "outQuad" },
    { to: 0, duration: 320, ease: "outBack(2.5)" },
  ];

  const stop = () => {
    for (const anim of anims) anim.cancel();
    anims = [];
    clearTimeout(guard);
  };

  const set = (open: boolean) => {
    stop();
    bounds = measure();
    panel.style.overflowY = "hidden";
    hideFrame ??= requestAnimationFrame(() => {
      trigger.style.opacity = "0";
      // ホバー中のボタンと面では色が違うため、開くときは面を、閉じた後はボタンを、もう一方の色から移す（CSS の transition）
      trigger.style.backgroundColor = surface;
      panel.style.backgroundColor = "";
    });
    // 面はボタンに重なって開くため、ダブルクリックの2回目で項目を選ばないようにする
    content.style.pointerEvents = "none";
    if (open) guard = window.setTimeout(() => (content.style.pointerEvents = ""), OPEN_MS);
    const done = () => {
      draw();
      if (open) panel.style.overflowY = "auto";
    };
    if (reducedMotion()) {
      state.w = state.h = open ? 1 : 0;
      state.right = state.bottom = 0;
      for (const item of items) item.style.opacity = open ? "1" : "0";
      face.style.opacity = open ? "0" : "1";
      return done();
    }
    draw();
    anims = [
      animate(state, {
        w: { to: open ? 1 : 0, duration: WIDTH_MS, ease: "outCubic" },
        h: { to: open ? 1 : 0, ease: open ? openSpring : closeSpring },
        bottom: recoil(open ? 0 : LAND_MS),
        right: recoil(RIGHT_LAG + (open ? 0 : LAND_MS)),
        onUpdate: draw,
        onComplete: done,
      }),
      fadeFace(face, open),
      // 面が伸びる向きに合わせて、下の項目から現れる
      fadeItems(items, open, blur, "last"),
    ];
  };

  if (!reducedMotion()) hideItems(items, blur);
  panel.style.backgroundColor = getComputedStyle(trigger).backgroundColor;
  draw();
  // ポップアップの位置は、挿入した後に決まる。画面やボタンの大きさが変わったときも測り直す
  const resize = new ResizeObserver(() => {
    bounds = measure();
    draw();
  });
  for (const el of [popup, content, trigger]) resize.observe(el);

  return {
    open: () => set(true),
    close: () => set(false),
    cancel() {
      resize.disconnect();
      listening.abort();
      stop();
      if (hideFrame !== undefined) cancelAnimationFrame(hideFrame);
      trigger.style.opacity = trigger.style.backgroundColor = "";
      for (const { el } of pushed) {
        el.style.transform = el.style.opacity = el.style.pointerEvents = "";
      }
    },
  };
}
