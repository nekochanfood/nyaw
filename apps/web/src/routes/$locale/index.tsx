import { createFileRoute } from "@tanstack/react-router";
import { createTimeline, stagger } from "animejs";
import { useLayoutEffect, useRef, useSyncExternalStore } from "react";

import { translate, useLocale, useT } from "@/i18n/index";
import { IntroLogoSlot, pageVisible } from "@/layout/IntroLogo";
import { useIntroPending, useLoadingDone } from "@/layout/Loading";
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
 * ランディングページ。フルロゴを上下左右の中央に置き、下の右にボタンを置く（プライマリカラー）。ボタンは、nyaw が動く OS
 * （User-Agent で見る）ではダウンロード（左に、通常の色の「nyaw とは？」を添える）、動かない OS では「nyaw とは？」だけを置き、機能紹介へ移る。
 * sm 以上ではカードの右下に置き、sm 未満ではロゴの下に縦に並べる（ダウンロードを上にする）。
 * ボタンの後ろ（sm 以上）には、丸を弱めるグラデーションを敷く。下の余白は本文の左右の余白（--content-pad-x）、右の余白は、カードが 3:2 になるとき（styles.css の --frame-room が 0 以上）にその 1.5 倍（横と縦が 3:2。--corner-margin-x）。
 * ボタンは、読み込み画面が消えたら、下から上へ出てくる（styles.css の .motion が、動きが始まるまで隠す）。
 * 最初に開いたときは、読み込み画面のイントロがロゴの置き場所へ移る
 */
function Landing() {
  const pending = useIntroPending();
  const loaded = useLoadingDone();
  const ref = useRef<HTMLDivElement>(null);
  const t = useT("landing");
  const nav = useT("nav");
  const locale = useLocale();
  const supported = useSupportedOS();
  useLayoutEffect(() => {
    const el = ref.current;
    // イントロから開いたときは、読み込み画面がページに入れ替わって消える（pending が外れる）まで待つ。それまでは、
    // ページが透けて見える前の読み込み画面の下で動いてしまい、見えないうちに終わる
    if (!loaded || pending || !el || reducedMotion()) return;
    const rise = { opacity: [0, 1], y: [32, 0], duration: 800, ease: "out(3)" };
    let timeline: ReturnType<typeof createTimeline> | undefined;
    let cancelled = false;
    // ページ全体のフェードイン（PageTransition）が始まってから動かす。その前に動かすと、見えないうちに終わってしまう
    void pageVisible(el).then(() => {
      if (cancelled) return;
      timeline = createTimeline().add(
        el.querySelectorAll("[data-landing-item]"),
        { ...rise, delay: stagger(50, { start: 300 }) },
        0,
      );
    });
    return () => {
      cancelled = true;
      timeline?.cancel();
    };
  }, [loaded, pending]);
  return (
    <div className="relative flex grow flex-col items-center justify-center gap-10 p-(--content-pad-x)">
      <IntroLogoSlot pending={pending} />
      {/* 下の帯のボタンの後ろは、丸と色が紛れるので、カードの地の色へ溶かして丸を弱める（アプリのセットアップと同じ） */}
      <div
        aria-hidden
        className="brand-fade pointer-events-none max-sm:hidden absolute inset-x-0 bottom-0 h-[calc(var(--content-pad-x)*2+3.5rem)] bg-linear-to-t from-card to-transparent"
      />
      <div
        ref={ref}
        className="flex w-full max-w-xs flex-col-reverse gap-4 sm:absolute sm:inset-x-0 sm:bottom-0 sm:max-w-none sm:flex-row sm:items-end sm:justify-end sm:px-(--corner-margin-x) sm:pb-(--content-pad-x)"
      >
        {/* ダウンロードを出せるときは、その左に「nyaw とは？」を通常の色のボタンで添える */}
        {supported && (
          <ButtonLink
            data-landing-item
            to="/$locale/features"
            params={{ locale }}
            variant="tonal"
            size="xl"
            className="max-sm:justify-center"
          >
            {t("what_is")}
          </ButtonLink>
        )}
        <ButtonLink
          data-landing-item
          to={supported ? "/$locale/download" : "/$locale/features"}
          params={{ locale }}
          className="max-sm:justify-center"
          variant="primary"
          size="xl"
        >
          {supported ? nav("download") : t("what_is")}
        </ButtonLink>
      </div>
    </div>
  );
}
