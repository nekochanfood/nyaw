import { createFileRoute } from "@tanstack/react-router";
import { createTimeline, stagger } from "animejs";
import { type RefObject, useLayoutEffect, useRef, useSyncExternalStore } from "react";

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
 * 見出しとボタン（[data-landing-item]）を、後ろ（sm 以上では右）から順に、下から上へ、その後ろのグラデーション（[data-landing-fade]）を滑らかに出す。動きが始まるまでは styles.css の .motion が隠す。
 * ページ全体のフェードイン（PageTransition）が始まってから、ロゴが置き場所へ移る動きと同じ時間（SLIDE_MS）と緩急で動かす。
 * イントロから開いたときは、読み込み画面が本文のカードの形に縮む間に、写し（introGhosts.ts）が同じ時間で出して済ませるので、ここでは動かさない。
 * それより前だと、読み込み画面かページの透明な間に動いて、見えないうちに終わる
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
 * ランディングページ。フルロゴを上下左右の中央に置き、左下に見出し、右下にボタンを置く。最初に開いたときは、読み込み画面のイントロが
 * ロゴの置き場所へ移る。
 * - nyaw が動く OS（User-Agent で見る）では、ダウンロード（プライマリカラー）の左に、通常の色の「nyaw とは？」を置く。
 *   動かない OS では、「nyaw とは？」だけをプライマリカラーで置く。どちらも機能紹介へ移る。
 * - sm 以上ではカードの下に置く（見出しは左、ボタンは右）。下の余白は --content-pad-x の 1.5 倍、左右の余白はカードが 3:2 のときだけさらにその 1.5 倍
 *   （横と縦が 3:2。styles.css の --corner-margin-x、-y）。後ろには、丸を弱めるグラデーションを敷く。
 *   sm 未満では、カードの下の左端にそろえ、見出し、ボタンの順に縦に並べる（ダウンロードを上にする）。ロゴはカードの中央のままで、
 *   下の領域がロゴの下に収まらなければ、カードが縦に伸びる（ロゴには食い込まない）。
 */
function Landing() {
  const pending = useIntroPending();
  const t = useT("landing");
  const nav = useT("nav");
  const locale = useLocale();
  const supported = useSupportedOS();
  const bottom = useRef<HTMLDivElement>(null);
  useRiseIn(bottom, pending);
  // 2 つのボタンで共通の指定
  const common = {
    "data-landing-item": true,
    params: { locale },
    size: "xl",
  } as const;
  return (
    <div className="relative grid grow grid-rows-[1fr_auto_1fr]">
      {/*
        ロゴはカードの中央に置く。上下の行は同じ高さなので、狭い画面で下の見出しとボタンを流れの中に置いても、ロゴは動かない。
        下の領域がロゴの下に収まらないときは、上下の行がそろって伸び、カードが縦に伸びる（ロゴには食い込まない）
      */}
      <div className="row-start-2 flex items-center justify-center p-(--content-pad-x)">
        <IntroLogoSlot pending={pending} />
      </div>
      <div
        ref={bottom}
        data-landing-bottom
        className="isolate row-start-3 flex flex-col items-start gap-6 self-end px-(--corner-margin-x) pt-8 pb-(--corner-margin-y) sm:absolute sm:inset-x-0 sm:bottom-0 sm:flex-row sm:items-end sm:justify-between sm:pt-0"
      >
        {/* 後ろは、丸と色が紛れるので、カードの地の色へ溶かして丸を弱める（アプリのセットアップと同じ）。狭い画面では入れ物いっぱい、sm 以上では見出し（2 行）と上下の余白の高さ */}
        <div
          aria-hidden
          data-landing-fade
          className="pointer-events-none absolute inset-x-0 top-0 bottom-0 -z-10 bg-linear-to-t from-card to-transparent sm:top-auto sm:h-[calc(var(--corner-margin-y)*2+5rem)]"
        />
        <h1
          data-landing-item
          className="text-2xl leading-tight font-bold tracking-tight text-balance sm:max-w-md lg:text-3xl"
        >
          {t("heading")}
        </h1>
        <div className="flex flex-col-reverse gap-4 sm:flex-row">
          {supported && (
            <ButtonLink {...common} to="/$locale/features" variant="tonal">
              {t("what_is")}
            </ButtonLink>
          )}
          <ButtonLink
            {...common}
            to={supported ? "/$locale/download" : "/$locale/features"}
            variant="primary"
          >
            {supported ? nav("download") : t("what_is")}
          </ButtonLink>
        </div>
      </div>
    </div>
  );
}
