import { createFileRoute } from "@tanstack/react-router";
import { createTimeline, stagger } from "animejs";
import { type RefObject, useLayoutEffect, useRef, useSyncExternalStore } from "react";

import { usePrepareAbout } from "@/about/prepare";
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
 * 見出しとボタン（`[data-landing-item]`）を後ろ（md 以上では右）から順に下から上へ、背後のグラデーション
 * （`[data-landing-fade]`）を滑らかに表示する。アニメーション開始までは `styles.css` の `.motion` で隠す。
 * ページ全体のフェードイン（`PageTransition`）が始まってから、ロゴが配置先へ移動するのと同じ再生時間（`SLIDE_MS`）とイージングで動かす
 * （ページが透明な間に動くと見えないうちに終了する）。
 * イントロから開いたときは、読み込み画面が本文カードの形に縮む間にゴースト（`introGhosts.ts`）が演出を終えるため動かさない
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
 * ランディングページ。フルロゴをカード中央に配置し、その下部に見出しとボタンを置く。初回表示時は読み込み画面の
 * イントロがロゴの配置先へ移動する。
 * - nyaw が動作する OS（User-Agent で判定）では、ダウンロード（プライマリカラー）の左に通常色の「nyaw とは？」を置く。
 *   非対応 OS では「nyaw とは？」のみをプライマリカラーで置く。どちらも機能紹介へ遷移する。
 * - md 以上では見出しを左、ボタンを右に並べる。余白は `styles.css` の `--corner-margin-x`、`--corner-margin-y`（カードが3:2のときは横と縦が3:2）。
 *   md 未満では左端に揃え、見出しの下にボタンを横並びにする。
 * - 背面には背景の円を弱めるグラデーションを敷く。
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
  // 2つのボタンで共通のプロパティー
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
        {/* 背面は背景の円と色が紛れるため、カードの背景色へフェードさせて円を弱める（アプリのセットアップ画面と同じ）。コンテナ下端からボタンと下余白の高さ分だけ敷く。ロゴは前面（`z-10`）にあるため重なっても隠れない */}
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
