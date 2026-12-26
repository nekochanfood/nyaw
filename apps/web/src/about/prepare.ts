import { useRouter } from "@tanstack/react-router";
import { useEffect } from "react";

import { abandonScenes, forgetScenes, loadScene } from "@/about/scene";
import { useLoadingDone } from "@/layout/Loading";
import { reducedMotion } from "@/motion/reducedMotion";

let cancel = () => {};

/**
 * About ページのコードとステージ画像を、ランディングページの初期読み込み完了後のアイドル時に事前読み込みする。
 * クリック後に読み込みを始めると、カードからパネルへの変形アニメーションに読み込みとデコードが重なるため。
 * ページ離脱時に解放する。データ節約モードやアニメーション軽減設定時は事前読み込みを行わない
 */
export function usePrepareAbout(locale: string, pending: boolean) {
  const router = useRouter();
  const loaded = useLoadingDone();
  useEffect(() => {
    if (!loaded || pending) return;
    const prepare = () => {
      const { connection } = navigator as { connection?: { saveData?: boolean } };
      if (reducedMotion() || connection?.saveData) return;
      void router.preloadRoute({ to: "/$locale/about", params: { locale } }).catch(() => {});
      void loadScene(locale).catch(() => {});
    };
    // Safari には requestIdleCallback がない
    if ("requestIdleCallback" in window) {
      const idle = requestIdleCallback(prepare);
      cancel = () => cancelIdleCallback(idle);
    } else {
      const timer = setTimeout(prepare, 1000);
      cancel = () => clearTimeout(timer);
    }
    return () => {
      cancel();
      cancel = () => {};
      forgetScenes();
    };
  }, [router, locale, loaded, pending]);
}

/**
 * ランディングページから About 以外のページへ遷移開始したら事前読み込みを中断する。
 * 読み込みとデコードが重なると、WebKit では離脱トランジションが1秒ほど停止するため
 */
export function stopPreparingAbout() {
  cancel();
  abandonScenes();
}
