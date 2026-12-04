import { createFileRoute } from "@tanstack/react-router";
import { createTimeline } from "animejs";
import { useLayoutEffect, useRef } from "react";

import { translate } from "@/i18n/index";
import { IntroLogoSlot, pageVisible } from "@/layout/IntroLogo";
import { useIntroPending, useLoadingDone } from "@/layout/Loading";
import { useNavItems } from "@/layout/nav";
import { reducedMotion } from "@/motion/reducedMotion";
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

/**
 * ランディングページ。フルロゴを上下左右の中央に置き、下の右にダウンロードを置く（プライマリカラー）。
 * ボタンの後ろには、丸を弱めるグラデーションを敷く。下の余白は本文の左右の余白（--content-pad-x）、右の余白はその 1.5 倍で、横と縦は 3:2。
 * ボタンは、読み込み画面が消えたら、下から上へ出てくる（styles.css の .motion が、動きが始まるまで隠す）。
 * 最初に開いたときは、読み込み画面のイントロがロゴの置き場所へ移る
 */
function Landing() {
  const pending = useIntroPending();
  const loaded = useLoadingDone();
  const ref = useRef<HTMLDivElement>(null);
  const items = useNavItems();
  const download = items.find((item) => item.to === "/$locale/download");
  useLayoutEffect(() => {
    const el = ref.current;
    if (!loaded || !el || reducedMotion()) return;
    const rise = { opacity: [0, 1], y: [32, 0], duration: 800, ease: "out(3)" };
    let timeline: ReturnType<typeof createTimeline> | undefined;
    let cancelled = false;
    // ページ全体のフェードイン（PageTransition）が始まってから動かす。その前に動かすと、見えないうちに終わってしまう
    void pageVisible(el).then(() => {
      if (cancelled) return;
      timeline = createTimeline().add(
        el.querySelectorAll("[data-landing-item]"),
        { ...rise, delay: 300 },
        0,
      );
    });
    return () => {
      cancelled = true;
      timeline?.cancel();
    };
  }, [loaded]);
  return (
    <div className="relative flex grow items-center justify-center p-(--content-pad-x)">
      <IntroLogoSlot pending={pending} />
      {/* 下の帯のボタンの後ろは、丸と色が紛れるので、カードの地の色へ溶かして丸を弱める（アプリのセットアップと同じ） */}
      <div
        aria-hidden
        className="brand-fade pointer-events-none absolute inset-x-0 bottom-0 h-[calc(var(--content-pad-x)*2+3rem)] bg-linear-to-t from-card to-transparent"
      />
      <div
        ref={ref}
        className="absolute inset-x-0 bottom-0 flex items-end justify-end gap-4 px-[calc(var(--content-pad-x)*1.5)] pb-(--content-pad-x)"
      >
        {download && (
          <ButtonLink
            data-landing-item
            to={download.to}
            params={download.params}
            variant="primary"
            size="lg"
          >
            {download.label}
          </ButtonLink>
        )}
      </div>
    </div>
  );
}
