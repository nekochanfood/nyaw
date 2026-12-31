import { createFileRoute } from "@tanstack/react-router";
import { useCallback, useState, useSyncExternalStore } from "react";

import { usePrepareAbout } from "@/about/prepare";
import { translate, useLocale, useT } from "@/i18n/index";
import { IntroLogoSlot, preloadIntroLogo } from "@/layout/IntroLogo";
import { useIntroPending } from "@/layout/Loading";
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
  loader: () => preloadIntroLogo(),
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
  // 別のページから移ってきたときは、ロゴの配置先がイントロを再生する。先読みが重なると再生が止まって見えるため、終わるまで待つ
  const [played, setPlayed] = useState(() => pending || reducedMotion());
  const onPlayed = useCallback(() => setPlayed(true), []);
  usePrepareAbout(locale, pending || !played);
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
        <IntroLogoSlot pending={pending} onPlayed={onPlayed} />
      </div>
      <div
        data-landing-bottom
        // 読み込み画面のイントロの間だけ隠す（styles.css）。別のページから移ってきたときは、ページと一緒に登場させる
        data-pending={pending ? "" : undefined}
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
