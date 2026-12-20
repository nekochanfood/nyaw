import { useRouter } from "@tanstack/react-router";
import { useEffect } from "react";

import { abandonScenes, forgetScenes, loadScene } from "@/about/scene";
import { useLoadingDone } from "@/layout/Loading";
import { reducedMotion } from "@/motion/reducedMotion";

let cancel = () => {};

/**
 * About ページのコードと舞台の絵を、ランディングページが落ち着いてから手の空いたときに用意する。押してから用意すると、
 * カードがパネルに変わる動きに読み込みと展開が重なる。ページを離れたら手放す。通信量を減らす設定と、動きを減らす設定では用意しない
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
 * ランディングページから About 以外へ出始めたら、用意をやめる。読み込みと展開が重なると、WebKit ではページを出る動きが
 * 1 秒ほど止まる
 */
export function stopPreparingAbout() {
  cancel();
  abandonScenes();
}
