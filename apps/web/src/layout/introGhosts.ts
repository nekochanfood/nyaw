import { easeInOutCubic, SLIDE_MS } from "@/layout/loadingTransition";

/*
  ランディングページを最初に開いたとき、読み込み画面が本文のカードの形に縮む間は、ページの中身は画面の下に隠れている。
  下の見出しとボタン（[data-landing-item]）と、その後ろのグラデーション（[data-landing-fade]）は、その間にも出したいので、
  写しを読み込み画面の上に置き、ロゴが置き場所へ移る動き（loadingTransition の slide）と同じ時間と緩急で出す。
  動き終えたら、本物を同じ見た目で出して、読み込み画面ごと写しを外す
*/

/** 見出しとボタンが動き出す間隔（ms）。後ろ（右）から順に出す */
const STAGGER_MS = 50;
/** 出てくる前の、下へのずれ（px）。ここから上へ上がって出る */
const RISE = 32;

/** 写しを置く。出すものがなければ null */
export function createGhosts(screen: HTMLElement) {
  const shown = (el: HTMLElement) => el.getClientRects().length > 0;
  const items = [...document.querySelectorAll<HTMLElement>("[data-landing-item]")].filter(shown);
  const fades = [...document.querySelectorAll<HTMLElement>("[data-landing-fade]")].filter(shown);
  if (items.length === 0) return null;

  // 色は、本文のカードと同じブランドのテーマ（styles.css の [data-brand]）で解決する
  const layer = document.createElement("div");
  layer.setAttribute("data-brand", "");
  layer.setAttribute("aria-hidden", "true");
  Object.assign(layer.style, { position: "fixed", inset: "0", pointerEvents: "none", zIndex: "1" });
  const ghost = (real: HTMLElement) => {
    const copy = real.cloneNode(true) as HTMLElement;
    copy.inert = true;
    copy.style.opacity = "0";
    layer.append(copy);
    return { real, copy };
  };
  // 後ろのグラデーションを先に置く（あとから置いた写しほど手前に描かれ、見出しとボタンを覆ってしまう）
  const fadePairs = fades.map(ghost);
  const pairs = items.map(ghost);
  screen.append(layer);

  /** 写しを、本物の今の位置と大きさに合わせる。本物はページのフェードインで動くので、毎フレーム合わせる */
  const place = ({ real, copy }: ReturnType<typeof ghost>, dy: number) => {
    const rect = real.getBoundingClientRect();
    Object.assign(copy.style, {
      position: "fixed",
      left: `${rect.left}px`,
      top: `${rect.top + dy}px`,
      width: `${rect.width}px`,
      height: `${rect.height}px`,
      zIndex: "auto",
    });
  };
  const last = pairs.length - 1;
  return {
    /** 動き出してからの時間（ms）で、写しを動かす。どれも slide が終わる時（SLIDE_MS）に終える */
    update(elapsed: number) {
      pairs.forEach((pair, i) => {
        const delay = (last - i) * STAGGER_MS;
        const e = easeInOutCubic(Math.min(Math.max((elapsed - delay) / (SLIDE_MS - delay), 0), 1));
        pair.copy.style.opacity = `${e}`;
        place(pair, RISE * (1 - e));
      });
      const e = easeInOutCubic(Math.min(elapsed / SLIDE_MS, 1));
      for (const pair of fadePairs) {
        pair.copy.style.opacity = `${e}`;
        place(pair, 0);
      }
    },
    /** 本物を出して（写しと同じ最後の見た目）、ページ側の登場の動き（useRiseIn）はしないようにする */
    finish() {
      for (const { real } of [...pairs, ...fadePairs]) real.style.opacity = "1";
      for (const { real } of pairs)
        real.closest<HTMLElement>("[data-landing-bottom]")!.dataset.ghosted = "";
      layer.remove();
    },
    destroy: () => layer.remove(),
  };
}
