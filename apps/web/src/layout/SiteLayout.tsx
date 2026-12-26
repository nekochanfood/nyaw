import { useRouterState } from "@tanstack/react-router";
import { type ReactNode, useEffect } from "react";

import { Bubbles, useBubblesPage } from "@/bubbles/Bubbles";
import { useLocale, useT } from "@/i18n/index";
import { Footer } from "@/layout/Footer";
import { Header } from "@/layout/Header";
import { OutlineCorner } from "@/layout/OutlineCorner";
import { PageTransition } from "@/layout/PageTransition";
import { ScrollTop } from "@/layout/ScrollTop";
import { useSmoothScroll } from "@/motion/useSmoothScroll";
import { TooltipProvider } from "@/ui/Popup";
import { cx } from "@/ui/variants";

/** メニューのボタン、本文のカード、フッターを並べる、ページ共通の枠 */
export function SiteLayout({ children }: { children: ReactNode }) {
  const t = useT("nav");
  const locale = useLocale();
  useSmoothScroll();
  // ドキュメントのページは、本文の <main> と本文の位置（#nd-page）を fumadocs-ui が持つ。存在しないページは含めない
  const docsPage = useRouterState({
    select: (s) => s.matches.some((m) => m.routeId === "/$locale/docs/$" && m.status === "success"),
  });
  const Main = docsPage ? "div" : "main";
  const landing = useBubblesPage();
  const download = useRouterState({
    select: (s) => s.matches.some((m) => m.routeId === "/$locale/download"),
  });
  const branded = landing || download;
  // ページを遷移しても <html> は再描画されないため、言語を切り替えたら同期する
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
      {/* メニューのボタンは、本文のカードの左上の角をえぐった所に置く */}
      <Header />
      <OutlineCorner />
      {/*
        本文を載せるコンテナ。幅は frame-x が決め（高さから 3:2 を作れるときは 3:2、幅が足りないときは画面幅いっぱい）、
        高さは帯の内側の高さを下限にして、コンテンツが収まらないときは縦に伸びる。
        どのページも、このコンテナ（角丸のカード）で囲む。ブランドのページは --card、標準のページは --frame を背景色にする。
        下端だけを丸め、その先の黒い外枠にフッターが続く。上端の角は、ビューポートに固定した
        外枠（__root）が丸める。clip は hidden と違いスクロールコンテナを作らないため、内部の sticky が効いたまま角でクリップできる。
        角はここだけ通常の角丸にし、半径も倍率を掛ける前の値にする
      */}
      <div
        data-card
        data-brand={branded ? "" : undefined}
        className={cx(
          "frame-x relative isolate flex min-h-(--frame-height) flex-col overflow-clip",
          landing && "brand-wipe",
          download && "download-sky",
          "rounded-b-(--frame-radius-base) [corner-shape:round]",
          branded ? "bg-card" : "bg-frame",
        )}
      >
        {landing && <Bubbles />}
        <Main id="main" className="flex grow flex-col">
          <PageTransition>{children}</PageTransition>
        </Main>
      </div>
      {/* ページの先頭へ戻るボタンは、カードの直後に置く（カードの下端で止まる） */}
      <ScrollTop />
      <Footer />
    </TooltipProvider>
  );
}
