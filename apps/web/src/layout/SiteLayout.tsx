import { useRouterState } from "@tanstack/react-router";
import { type ReactNode, useEffect } from "react";

import { Bubbles, useBubblesPage } from "@/bubbles/Bubbles";
import { useLocale, useT } from "@/i18n/index";
import { Footer } from "@/layout/Footer";
import { Header } from "@/layout/Header";
import { PageTransition } from "@/layout/PageTransition";
import { useScrollEdges } from "@/layout/useScrollEdges";
import { useSmoothScroll } from "@/motion/useSmoothScroll";
import { TooltipProvider } from "@/ui/Popup";

/** ヘッダー、本文のカード、フッターを並べる、ページ共通の枠 */
export function SiteLayout({ children }: { children: ReactNode }) {
  const t = useT("nav");
  const locale = useLocale();
  useSmoothScroll();
  useScrollEdges();
  // ドキュメントのページは、本文の <main> と本文の位置（#nd-page）を fumadocs-ui が持つ。本文の上下の端の
  // ぼかしは、固定した目次にかかるので置かない。存在しないページは含めない
  const docsPage = useRouterState({
    select: (s) => s.matches.some((m) => m.routeId === "/$locale/docs/$" && m.status === "success"),
  });
  const Main = docsPage ? "div" : "main";
  // 背景の丸は、ランディングページの本文の後ろにだけ出す
  const landing = useBubblesPage();
  // ページを移っても <html> は描き直されないので、言語を切り替えたら合わせる
  useEffect(() => {
    document.documentElement.lang = locale;
  }, [locale]);
  return (
    <TooltipProvider delay={400}>
      <a
        href={docsPage ? "#nd-page" : "#main"}
        className="fixed top-4 left-4 z-(--layer-top) -translate-y-24 rounded-full bg-neutral-text px-4 py-2 text-sm text-card focus:translate-y-0"
      >
        {t("skip")}
      </a>
      {/* ヘッダーは上辺の帯に載せる。本文のカードの外に置き、フッターと同じく帯の色の上に並ぶ */}
      <Header />
      {/*
        帯の内側に載る本文のカード。下端だけを丸め、その先の帯の色にフッターが続く。上端の角は、画面に固定した
        帯（__root）が丸める。上下の端には、帯にかかる本文をぼかす層（styles.css の .edge-fade）を置く。
        clip は hidden と違いスクロールの箱を作らないので、ぼかしの層の sticky が効いたまま角で切り取れる。
        角はここだけ通常の角丸にし、半径も倍率を掛ける前の値にする。Chromium では、スーパーエリプスの角で
        切り取った箱の内側にあると、ぼかしの層（backdrop-filter と mask-image）のマスクが効かなくなり、
        層が不透明のパネルになる
      */}
      <div className="frame-x relative isolate flex min-h-(--frame-height) flex-col overflow-clip rounded-b-(--frame-radius-base) bg-card [corner-shape:round]">
        {landing && <Bubbles />}
        {!docsPage && <div aria-hidden className="edge-fade edge-fade-top" />}
        <Main id="main" className="flex grow flex-col">
          <PageTransition>{children}</PageTransition>
        </Main>
        {!docsPage && <div aria-hidden className="edge-fade edge-fade-bottom" />}
      </div>
      <Footer />
    </TooltipProvider>
  );
}
