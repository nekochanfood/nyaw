import { easeInOutCubic, SLIDE_MS } from "@/layout/loadingTransition";

/*
  ランディングページを初回表示したとき、読み込み画面が本文カードの形に縮む間は、ページのコンテンツは画面の下に隠れている。
  下の見出しとボタン（[data-landing-item]）と、その後ろのグラデーション（[data-landing-fade]）はその間も表示したいため、
  クローンを読み込み画面の上に配置し、ロゴが配置先へ移る動き（loadingTransition の slide）と同じ時間とイージングで表示する。
  アニメーション完了後に本物を同じ見た目で表示し、読み込み画面ごとクローンを削除する
*/

/** 見出しとボタンが動き出す間隔（ms）。後ろ（右）から順に出す */
const STAGGER_MS = 50;
/** 出てくる前の、下へのずれ（px）。ここから上へ上がって出る */
const RISE = 32;

/** 写しを、読み込み画面の中のロゴ（logo）の手前に置く。出すものがなければ null */
export function createGhosts(screen: HTMLElement, logo: HTMLElement) {
  const shown = (el: HTMLElement) => el.getClientRects().length > 0;
  const items = [...document.querySelectorAll<HTMLElement>("[data-landing-item]")].filter(shown);
  const fades = [...document.querySelectorAll<HTMLElement>("[data-landing-fade]")].filter(shown);
  if (items.length === 0) return null;

  // 色は、本文のカードと同じブランドのテーマ（styles.css の [data-brand]）で解決する
  const layer = document.createElement("div");
  layer.setAttribute("data-brand", "");
  layer.setAttribute("aria-hidden", "true");
  Object.assign(layer.style, { position: "fixed", inset: "0", pointerEvents: "none" });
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
  // ロゴの下に置く（ロゴが動く間、グラデーションに隠れないように）
  screen.insertBefore(layer, logo);

  /** 写しを、本物の今の位置と大きさに合わせる。本物はページのフェードインで動くので、毎フレーム合わせる */
  const place = ({ real, copy }: ReturnType<typeof ghost>, dy: number) => {
    const rect = real.getBoundingClientRect();
    Object.assign(copy.style, {
      position: "fixed",
      left: `${rect.left}px`,
      top: `${rect.top + dy}px`,
      width: `${rect.width}px`,
      height: `${rect.height}px`,
    });
  };
  /** 動き出してからの時間（ms）と、動き出すまでの待ち（ms）から、出方（0〜1）を求める。待った分だけ縮めて、どれも SLIDE_MS で終える */
  const progress = (elapsed: number, delay: number) =>
    easeInOutCubic(Math.min(Math.max((elapsed - delay) / (SLIDE_MS - delay), 0), 1));
  const last = pairs.length - 1;
  return {
    /** 動き出してからの時間（ms）で、写しを動かす */
    update(elapsed: number) {
      pairs.forEach((pair, i) => {
        const e = progress(elapsed, (last - i) * STAGGER_MS);
        pair.copy.style.opacity = `${e}`;
        place(pair, RISE * (1 - e));
      });
      for (const pair of fadePairs) {
        pair.copy.style.opacity = `${progress(elapsed, 0)}`;
        place(pair, 0);
      }
    },
    /** 本物を出して（写しと同じ最後の見た目）、ページ側の登場の動き（useRiseIn）はしないようにする */
    finish() {
      for (const { real } of [...pairs, ...fadePairs]) real.style.opacity = "1";
      // アニメーション完了前にランディングページを離れていたら、フラグを付ける対象はない
      const bottom = document.querySelector<HTMLElement>("[data-landing-bottom]");
      if (bottom) bottom.dataset.ghosted = "";
      layer.remove();
    },
    destroy: () => layer.remove(),
  };
}
