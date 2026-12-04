import { createFileRoute } from "@tanstack/react-router";
import { createTimeline, stagger } from "animejs";
import { useLayoutEffect, useRef } from "react";

import { translate } from "@/i18n/index";
import { IntroLogoSlot } from "@/layout/IntroLogo";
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
 * ランディングページ。フルロゴを上下左右の中央に置き、下の左に機能紹介、ドキュメント、サポートを、右にダウンロードを置く。
 * ボタンの後ろには、丸を弱めるグラデーションを敷く。下の余白は本文の左右の余白（--content-pad-x）、左右の余白はその 1.5 倍で、横と縦は 3:2。ダウンロードだけがプライマリカラー、ほかは通常の色（tonal）。
 * ボタンは、読み込み画面が消えたら、ヘッダーの項目と同じく、左右同時に、左は左端から、右は右端から順に、下から上へ出てくる
 * （styles.css の .motion が、動きが始まるまで隠す）。最初に開いたときは、読み込み画面のイントロがロゴの置き場所へ移る
 */
function Landing() {
  const pending = useIntroPending();
  const loaded = useLoadingDone();
  const ref = useRef<HTMLDivElement>(null);
  const items = useNavItems();
  const download = items.find((item) => item.to === "/$locale/download");
  const others = items.filter((item) => item !== download);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!loaded || !el || reducedMotion()) return;
    const rise = { opacity: [0, 1], y: [32, 0], duration: 800, ease: "out(3)" };
    const side = (name: "left" | "right") =>
      el.querySelectorAll(`[data-landing-side="${name}"] [data-landing-item]`);
    const timeline = createTimeline()
      .add(side("left"), { ...rise, delay: stagger(50, { start: 300 }) }, 0)
      .add(side("right"), { ...rise, delay: stagger(50, { start: 300, from: "last" }) }, 0);
    return () => {
      timeline.cancel();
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
        className="absolute inset-x-0 bottom-0 flex items-end justify-between gap-4 px-[calc(var(--content-pad-x)*1.5)] pb-(--content-pad-x)"
      >
        <nav data-landing-side="left" className="flex flex-wrap gap-4">
          {others.map((item) => (
            <ButtonLink
              key={item.to}
              data-landing-item
              to={item.to}
              params={item.params}
              variant="tonal"
              size="lg"
            >
              {item.label}
            </ButtonLink>
          ))}
        </nav>
        {download && (
          <div data-landing-side="right">
            <ButtonLink
              data-landing-item
              to={download.to}
              params={download.params}
              variant="primary"
              size="lg"
            >
              {download.label}
            </ButtonLink>
          </div>
        )}
      </div>
    </div>
  );
}
