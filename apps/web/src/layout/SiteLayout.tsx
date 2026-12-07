import { useRouterState } from "@tanstack/react-router";
import { type ReactNode, useEffect } from "react";

import { Bubbles, useBubblesPage } from "@/bubbles/Bubbles";
import { useLocale, useT } from "@/i18n/index";
import { Footer } from "@/layout/Footer";
import { Header } from "@/layout/Header";
import { PageTransition } from "@/layout/PageTransition";
import { useSmoothScroll } from "@/motion/useSmoothScroll";
import { TooltipProvider } from "@/ui/Popup";
import { cx } from "@/ui/variants";

/** ヘッダー、本文のカード、フッターを並べる、ページ共通の枠 */
export function SiteLayout({ children }: { children: ReactNode }) {
  const t = useT("nav");
  const locale = useLocale();
  useSmoothScroll();
  // ドキュメントのページは、本文の <main> と本文の位置（#nd-page）を fumadocs-ui が持つ。存在しないページは含めない
  const docsPage = useRouterState({
    select: (s) => s.matches.some((m) => m.routeId === "/$locale/docs/$" && m.status === "success"),
  });
  const Main = docsPage ? "div" : "main";
  // ブランディングページ（ランディングページ）だけ、本文のカードにブランドのテーマを当て、後ろに丸を出す
  const landing = useBubblesPage();
  // About とダウンロードのページは、本文のカードを帯と同じ色にして、帯の内側と外側を一続きに見せる
  const flat = useRouterState({
    select: (s) =>
      s.matches.some((m) => m.routeId === "/$locale/about" || m.routeId === "/$locale/download"),
  });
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
        帯の内側に載る本文のカード。幅は frame-x が決め（高さから 3:2 を作れるときは 3:2、幅が足りないときは画面の幅いっぱい）、
        高さは帯の内側の高さを下限にして、中身が収まらないときは縦に伸びる。下端だけを丸め、その先の帯の色にフッターが続く。
        上端の角は、画面に固定した
        帯（__root）が丸める。clip は hidden と違いスクロールの箱を作らないので、中の sticky が効いたまま角で切り取れる。
        角はここだけ通常の角丸にし、半径も倍率を掛ける前の値にする。About とダウンロードのページは地が帯と同じ色で角が見えないので、横は
        切らない（特徴のカルーセルを画面の左右の端まで広げる）
      */}
      <div
        data-card
        data-flat={flat ? "" : undefined}
        data-brand={landing ? "" : undefined}
        className={cx(
          "frame-x relative isolate flex min-h-(--frame-height) flex-col rounded-b-(--frame-radius-base) [corner-shape:round]",
          flat ? "bg-frame overflow-y-clip" : "bg-card overflow-clip",
          landing && "brand-wipe",
        )}
      >
        {landing && <Bubbles />}
        <Main id="main" className="flex grow flex-col">
          <PageTransition>{children}</PageTransition>
        </Main>
      </div>
      <Footer />
    </TooltipProvider>
  );
}
