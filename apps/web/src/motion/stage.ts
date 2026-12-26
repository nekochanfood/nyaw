import type { AnyRouter } from "@tanstack/react-router";

/*
  ページ遷移の順序を制御するモジュール。`PageTransition` は、読み込み画面 → ページのフェードインの順に進め、
  ページ遷移時はフェードアウト → 次ページの描画収束待ち（`waitSettled`）→ フェードインの順に進める。
*/

/** これを超えたら、収束していなくてもフェードインする（読み込みが遅いときに空白のまま待たせない） */
const MAX_WAIT_MS = 2000;
/** 平常の間隔のフレームがこれだけ続いたら、収束したとみなす */
const QUIET_FRAMES = 3;

/**
 * 次のページの描画が収束するまで待つ。ルーターの読み込みが完了し、フレーム間隔が数フレーム続けて
 * 平常に戻ったら解決する。再描画や遅延読み込みがフェードインに重なると、フレームが落ちる。
 */
export function waitSettled(router: AnyRouter, signal: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    const start = performance.now();
    let last = -1;
    let min = Infinity;
    let quiet = 0;
    const tick = (now: number) => {
      if (signal.aborted) return;
      // 最初の1回は呼び出しからの経過時間なので、フレーム間隔にはカウントしない
      const dt = last < 0 ? Infinity : now - last;
      last = now;
      min = Math.min(min, dt);
      const busy = router.state.status === "pending";
      // 平常の間隔は見えた中で最短のもの。120Hz で揺れても待ち続けないよう 20ms までは許す
      quiet = !busy && dt < Math.max(min * 1.5, 20) ? quiet + 1 : 0;
      if (quiet >= QUIET_FRAMES || now - start > MAX_WAIT_MS) resolve();
      else requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
}

/**
 * 描画の前に `<html class="motion">` を付ける（`<head>` に埋め込む）。動きを減らす設定でなく、JavaScript が動く
 * ときだけ付き、動く要素は styles.css が最初から隠す。動きが始まる前に一瞬見えないようにするため。
 */
export const motionScript = `try{if(!matchMedia("(prefers-reduced-motion: reduce)").matches)document.documentElement.classList.add("motion")}catch(e){}`;
