/*
  ランディングページを最初に開いたとき、イントロの後で読み込み画面からページへ移る動き（Loading.tsx が進める）。
  ロゴを置き場所へ移しながら、読み込み画面を画面全体から本文のカードの形へ変える
*/
import { shapeLoadingBubbles } from "@/bubbles/intro";

/** ロゴが置き場所へ移る時間（ms） */
const SLIDE_MS = 800;
/** 移り終えてから、ページのフェードインが終わるのを待つ上限（ms） */
const SETTLE_LIMIT_MS = 2000;

const easeInOutCubic = (u: number) => (u < 0.5 ? 4 * u ** 3 : 1 - (2 - 2 * u) ** 3 / 2);

/**
 * node を、今の位置から target の位置と大きさへ滑らかに移す。target はページのフェードインで動くので、毎フレーム測り直して追う。
 * 移り終えたあとも、ページのフェードインが終わるまで追い続ける（途中で渡すと、ページと一緒に半透明になる）。
 * 位置と大きさは最初に一度だけ決め、あとは transform で動かす。配置からやり直さずに済み、移動量をデバイスのピクセルに
 * そろえられる（端数のピクセル位置で描くと、箱の端に古い画素が残ることがある）
 */
export function slide(
  node: HTMLElement,
  target: HTMLElement,
  cancelled: () => boolean,
  /** 移動の進み具合（0〜1）を毎フレーム受け取る */
  onProgress: (k: number) => void,
) {
  const from = node.getBoundingClientRect();
  const page = target.closest<HTMLElement>("[data-page]");
  const snap = (v: number) => Math.round(v * devicePixelRatio) / devicePixelRatio;
  Object.assign(node.style, {
    position: "fixed",
    left: `${from.left}px`,
    top: `${from.top}px`,
    width: `${from.width}px`,
    height: `${from.height}px`,
    transformOrigin: "0 0",
  });
  return new Promise<void>((resolve) => {
    const begin = performance.now();
    const tick = (now: number) => {
      const k = easeInOutCubic(Math.min((now - begin) / SLIDE_MS, 1));
      const to = target.getBoundingClientRect();
      const dx = snap((to.left - from.left) * k);
      const dy = snap((to.top - from.top) * k);
      const sx = 1 + (to.width / from.width - 1) * k;
      const sy = 1 + (to.height / from.height - 1) * k;
      node.style.transform = `translate(${dx}px, ${dy}px) scale(${sx}, ${sy})`;
      onProgress(k);
      const elapsed = now - begin;
      const settled = elapsed >= SLIDE_MS && (!page || getComputedStyle(page).opacity === "1");
      if (cancelled() || settled || elapsed >= SLIDE_MS + SETTLE_LIMIT_MS) resolve();
      else requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
}

/**
 * 読み込み画面の形を、画面全体（k が 0）から本文のカードの形（1）へ近づける。切り抜くだけなので、中の丸は動かない。
 * 丸を端で薄める枠も、切り抜きの縁に合わせて動かすので、k が 1 になると下のページと同じ見た目になる。
 * clip-path はスーパーエリプスの角を描けないので、対応するブラウザでは、対角線上の位置が合う半径にする
 */
export function shapeTo(screen: HTMLElement, card: Element, k: number) {
  const to = card.getBoundingClientRect();
  const radius = CSS.supports("corner-shape", "superellipse(1.4)") ? 28 : 24;
  const inset = (length: number) => Math.max(length, 0) * k;
  const insets = {
    top: inset(to.top),
    right: inset(screen.clientWidth - to.right),
    bottom: inset(screen.clientHeight - to.bottom),
    left: inset(to.left),
  };
  const { top, right, bottom, left } = insets;
  screen.style.clipPath = `inset(${top}px ${right}px ${bottom}px ${left}px round ${radius * k}px)`;
  shapeLoadingBubbles(screen, insets, k);
}
