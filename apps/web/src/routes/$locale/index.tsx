import { createFileRoute, useRouter } from "@tanstack/react-router";
import { createTimeline, stagger } from "animejs";
import { type RefObject, useEffect, useLayoutEffect, useRef, useSyncExternalStore } from "react";

import { forgetScenes, loadScene } from "@/about/scene";
import { translate, useLocale, useT } from "@/i18n/index";
import { IntroLogoSlot, pageVisible } from "@/layout/IntroLogo";
import { useIntroPending, useLoadingDone } from "@/layout/Loading";
import { SLIDE_MS } from "@/layout/loadingTransition";
import { reducedMotion } from "@/motion/reducedMotion";
import { isSupportedOS } from "@/platform";
import { pageTitle, seo } from "@/seo";
import { ButtonLink } from "@/ui/Button";

export const Route = createFileRoute("/$locale/")({
  head: ({ match }) => {
    const { locale, origin } = match.context;
    return seo({
      origin,
      locale,
      path: "/",
      title: pageTitle(translate(locale, "meta", "title")),
      description: translate(locale, "meta", "description"),
    });
  },
  component: Landing,
});

/** nyaw が動く OS か。サーバーとハイドレーションでは対応する側として描き、そのあと実際の User-Agent に合わせる */
const useSupportedOS = () =>
  useSyncExternalStore(
    () => () => {},
    () => isSupportedOS(navigator.userAgent),
    () => true,
  );

/**
 * 見出しとボタン（[data-landing-item]）を後ろ（md 以上では右）から順に下から上へ、その後ろのグラデーション
 * （[data-landing-fade]）を滑らかに出す。動きが始まるまでは styles.css の .motion が隠す。
 * ページ全体のフェードイン（PageTransition）が始まってから、ロゴが置き場所へ移る動きと同じ時間（SLIDE_MS）と緩急で動かす
 * （ページが透明な間に動くと、見えないうちに終わる）。
 * イントロから開いたときは、読み込み画面が本文のカードの形に縮む間に、写し（introGhosts.ts）が出して済ませるので動かさない
 */
function useRiseIn(ref: RefObject<HTMLElement | null>, pending: boolean) {
  const loaded = useLoadingDone();
  useLayoutEffect(() => {
    const el = ref.current;
    // 写し（introGhosts.ts）が読み込み画面の上で出したときは、もう済んでいる
    if (!loaded || pending || !el || reducedMotion() || "ghosted" in el.dataset) return;
    let cancelled = false;
    let timeline: ReturnType<typeof createTimeline> | undefined;
    void pageVisible(el).then(() => {
      if (cancelled) return;
      timeline = createTimeline()
        .add(
          el.querySelectorAll("[data-landing-item]"),
          {
            opacity: [0, 1],
            y: [32, 0],
            duration: SLIDE_MS,
            ease: "inOut(3)",
            delay: stagger(50, { from: "last" }),
          },
          0,
        )
        // ボタンの後ろのグラデーションは、場所を動かさず、ボタンと同じ時間をかけて滑らかに現れる
        .add(
          el.querySelectorAll("[data-landing-fade]"),
          { opacity: [0, 1], duration: SLIDE_MS, ease: "inOut(3)" },
          0,
        );
    });
    return () => {
      cancelled = true;
      timeline?.cancel();
    };
  }, [ref, loaded, pending]);
}

/**
 * About ページのコードと舞台の絵を、ランディングページが落ち着いてから手の空いたときに用意する。押してから用意すると、
 * カードがパネルに変わる動きに読み込みと展開が重なる。ページを離れたら手放す。通信量を減らす設定と、動きを減らす設定では用意しない
 */
function usePrepareAbout(locale: string, pending: boolean) {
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
    if (!("requestIdleCallback" in window)) {
      const timer = setTimeout(prepare, 1000);
      return () => {
        clearTimeout(timer);
        forgetScenes();
      };
    }
    const idle = requestIdleCallback(prepare);
    return () => {
      cancelIdleCallback(idle);
      forgetScenes();
    };
  }, [router, locale, loaded, pending]);
}

/**
 * ランディングページ。フルロゴをカードの中央に置き、その下の領域に見出しとボタンを置く。最初に開いたときは、読み込み画面の
 * イントロがロゴの置き場所へ移る。
 * - nyaw が動く OS（User-Agent で見る）では、ダウンロード（プライマリカラー）の左に、通常の色の「nyaw とは？」を置く。
 *   動かない OS では、「nyaw とは？」だけをプライマリカラーで置く。どちらも機能紹介へ移る。
 * - md 以上では、見出しを左、ボタンを右に並べる。余白は styles.css の --corner-margin-x、-y（カードが 3:2 のときは横と縦が 3:2）。
 *   md 未満では、左端にそろえ、見出しの下にボタンを横に並べる。
 * - 後ろには、丸を弱めるグラデーションを敷く。
 */
function Landing() {
  const pending = useIntroPending();
  const t = useT("landing");
  const nav = useT("nav");
  const locale = useLocale();
  const supported = useSupportedOS();
  const bottom = useRef<HTMLDivElement>(null);
  useRiseIn(bottom, pending);
  usePrepareAbout(locale, pending);
  // 2 つのボタンで共通の指定
  const common = {
    "data-landing-item": true,
    params: { locale },
    size: "xl",
  } as const;
  return (
    <div className="relative grid grow grid-rows-[1fr_auto_1fr]">
      {/*
        ロゴはカードの中央に置く。上下の行は同じ高さなので、下の見出しとボタンを流れの中に置いても、ロゴは動かない。
        下の領域がロゴの下に収まらないときは、上下の行がそろって伸び、カードが縦に伸びる（ロゴには食い込まない。
        後ろのグラデーションも、ロゴには重ならない）
      */}
      <div
        data-landing-logo
        className="relative z-10 row-start-2 flex items-center justify-center p-(--content-pad-x)"
      >
        <IntroLogoSlot pending={pending} />
      </div>
      <div
        ref={bottom}
        data-landing-bottom
        className="isolate row-start-3 flex flex-col items-start gap-6 self-end px-(--corner-margin-x) pt-8 pb-(--corner-margin-y) md:flex-row md:items-end md:justify-between md:pt-16"
      >
        {/* 後ろは、丸と色が紛れるので、カードの地の色へ溶かして丸を弱める（アプリのセットアップと同じ）。入れ物の下から、ボタンと下の余白の高さだけ敷く。ロゴは前に置く（z-10）ので、重なっても隠れない */}
        <div
          aria-hidden
          data-landing-fade
          className="pointer-events-none absolute inset-x-0 bottom-0 -z-10 h-[calc(var(--corner-margin-y)+4.5rem)] bg-linear-to-t from-card to-transparent"
        />
        <h1
          data-landing-item
          className="min-w-0 text-2xl leading-tight font-bold tracking-tight text-balance [word-break:auto-phrase] md:text-3xl xl:text-4xl"
        >
          {t("heading")}
        </h1>
        {/* 幅が足りないときは、見出しを折り返し、ボタンの文字は折り返さない */}
        <div className="flex shrink-0 gap-3 whitespace-nowrap md:gap-4">
          {supported && (
            <ButtonLink {...common} to="/$locale/about" variant="tonal">
              {t("what_is")}
            </ButtonLink>
          )}
          <ButtonLink
            {...common}
            to={supported ? "/$locale/download" : "/$locale/about"}
            variant="primary"
          >
            {supported ? nav("download") : t("what_is")}
          </ButtonLink>
        </div>
      </div>
    </div>
  );
}
