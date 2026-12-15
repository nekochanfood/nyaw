/*
  ランディングページを最初に開いたとき、イントロの後で読み込み画面からページへ移る動き（Loading.tsx が進める）。
  ロゴを置き場所へ移しながら、読み込み画面を画面全体から本文のカードの形へ変える
*/

/** ロゴが置き場所へ移る時間（ms） */
export const SLIDE_MS = 800;
/** 移り終えてから、ページのフェードインが終わるのを待つ上限（ms） */
const SETTLE_LIMIT_MS = 2000;

export const easeInOutCubic = (u: number) => (u < 0.5 ? 4 * u ** 3 : 1 - (2 - 2 * u) ** 3 / 2);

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
  /** 移動の進み具合（0〜1）と、動き出してからの時間（ms）を毎フレーム受け取る */
  onProgress: (k: number, elapsed: number) => void,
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
      const elapsed = now - begin;
      onProgress(k, elapsed);
      const settled = elapsed >= SLIDE_MS && (!page || getComputedStyle(page).opacity === "1");
      if (cancelled() || settled || elapsed >= SLIDE_MS + SETTLE_LIMIT_MS) resolve();
      else requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
}

/**
 * 角の 4 枚は、切り抜きの端から HANG px だけ外へはみ出して置く（はみ出しは切り抜きで見えない）。端の画素がそろわず、
 * 切り抜きの端に、読み込み画面の地の色が細い線に残るのを、枚の黒で覆う
 */
const HANG = 1;

/** 角の丸みを描く 4 枚。上下の端、左右の端と、拡大縮小の起点（画面の端の側の角） */
const CORNERS = [
  ["top", "left", `${HANG}px ${HANG}px`, "100% 100%"],
  ["top", "right", `calc(100% - ${HANG}px) ${HANG}px`, "0 100%"],
  ["bottom", "right", `calc(100% - ${HANG}px) calc(100% - ${HANG}px)`, "0 0"],
  ["bottom", "left", `${HANG}px calc(100% - ${HANG}px)`, "100% 0"],
] as const;

/**
 * 読み込み画面の形を、画面全体（k が 0）から本文のカードの形（1）へ近づける。切り抜くだけなので、中の丸は動かない。
 * k が 1 になると、下のページと同じ見た目になる。
 * 切り抜きは角丸なしの矩形にし、角の丸みは、外枠の色の小さな 4 枚を角に重ねて描く。角丸の切り抜き（clip-path の round）は、
 * 中に独立した描画の層があると毎フレーム描き直すマスクが要り、Android ではそれが間に合わないフレームで読み込み画面が丸ごと
 * 消えて点滅する。
 */
export function shapeTo(screen: HTMLElement, card: Element, k: number) {
  const to = card.getBoundingClientRect();
  // カードの角の半径（通常の角丸。外枠の内側の角と同じ値）
  const radius = Number.parseFloat(getComputedStyle(card).borderBottomLeftRadius) || 24;
  // 画面の端からカードの端までの長さ
  const inset = (length: number) => `${Math.max(length, 0) * k}px`;
  const insets = {
    top: inset(to.top),
    right: inset(screen.clientWidth - to.right),
    bottom: inset(screen.clientHeight - to.bottom),
    left: inset(to.left),
  };
  screen.style.clipPath = `inset(${insets.top} ${insets.right} ${insets.bottom} ${insets.left})`;
  CORNERS.forEach(([y, x, origin, center], i) => {
    let corner = screen.querySelector<HTMLElement>(`:scope > [data-corner="${i}"]`);
    if (!corner) {
      corner = document.createElement("div");
      corner.dataset.corner = `${i}`;
      Object.assign(corner.style, {
        position: "absolute",
        width: `${radius + HANG}px`,
        height: `${radius + HANG}px`,
        transformOrigin: origin,
        background: `radial-gradient(circle at ${center}, transparent ${radius - 0.5}px, var(--outer) ${radius}px)`,
      });
      screen.append(corner);
    }
    corner.style[y] = `calc(${insets[y]} - ${HANG}px)`;
    corner.style[x] = `calc(${insets[x]} - ${HANG}px)`;
    corner.style.transform = `scale(${k})`;
  });
}
