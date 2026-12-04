import { ArrowDownIcon } from "@phosphor-icons/react";
import { createFileRoute } from "@tanstack/react-router";
import { animate } from "animejs";
import { useLayoutEffect, useRef, useState } from "react";

import { DashboardStage } from "@/features/DashboardStage";
import { clearHandoff, ease, MORPH_MS, peekHandoff } from "@/features/handoff";
import { translate, useT } from "@/i18n/index";
import { pageVisible } from "@/layout/IntroLogo";
import { reducedMotion } from "@/motion/reducedMotion";
import { pageTitle, seo } from "@/seo";

export const Route = createFileRoute("/$locale/features")({
  head: ({ match }) => {
    const { locale, origin } = match.context;
    return seo({
      origin,
      locale,
      path: "/features",
      title: pageTitle(translate(locale, "meta", "features_title")),
      description: translate(locale, "meta", "features_description"),
    });
  },
  component: FeaturesPage,
});

/** 見出しと下へのボタンが下から出てくる時間（ms） */
const RISE_MS = 600;

/**
 * 機能のページ。最初の画面は、帯と同じ色の地の前に three.js で組んだダッシュボード（DashboardStage）を置き、下に
 * 「これが nyaw です。」と、その下の説明へ移るボタンを置く。余白はランディングページの下の見出しとボタンと同じ
 * （--corner-margin-x、-y）。ランディングページから移ってきたときは、本文のカードがパネルに変わり、それが落ち着く頃に
 * 見出しとボタンが下から出てくる。説明（#details）はまだない
 */
function FeaturesPage() {
  const t = useT("features");
  // ランディングページからの受け渡し。描き直しても同じものを使う
  const [handoff] = useState(peekHandoff);
  useLayoutEffect(clearHandoff, []);
  const bottom = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = bottom.current;
    if (!el || reducedMotion()) return;
    let cancelled = false;
    let anim: ReturnType<typeof animate> | undefined;
    // 受け渡しがなければ、ページのフェードインに合わせて出す
    void (handoff ? Promise.resolve() : pageVisible(el)).then(() => {
      if (cancelled) return;
      anim = animate(el.querySelectorAll("[data-features-item]"), {
        opacity: [0, 1],
        y: [32, 0],
        duration: RISE_MS,
        ease,
        delay: handoff ? MORPH_MS - RISE_MS : 0,
      });
    });
    return () => {
      cancelled = true;
      anim?.cancel();
    };
  }, [handoff]);

  return (
    <>
      {/* スクロールした中身が帯の内側の上端で急に切れないよう、帯の色へ溶かす（styles.css の .scroll-fade） */}
      <div aria-hidden className="pointer-events-none sticky top-(--frame-top) z-10 h-0">
        <div className="scroll-fade h-16 md:h-24" />
      </div>
      <section data-handoff={handoff ? "" : undefined} className="relative h-(--frame-height)">
        <DashboardStage handoff={handoff} />
        <div
          ref={bottom}
          className="absolute inset-x-0 bottom-0 flex items-end justify-between gap-6 px-(--corner-margin-x) pb-(--corner-margin-y)"
        >
          <h1
            data-features-item
            className="min-w-0 text-2xl leading-tight font-bold tracking-tight text-balance [word-break:auto-phrase] md:text-3xl xl:text-4xl"
          >
            {t("heading")}
          </h1>
          {/* ボタンの形は持たず、下へ動き続けるアイコンだけを見せる。押せば説明へ移る */}
          <a data-features-item href="#details" aria-label={t("more")} className="shrink-0 p-2">
            <ArrowDownIcon className="scroll-hint size-8 md:size-9" weight="bold" />
          </a>
        </div>
      </section>
      <div id="details" />
    </>
  );
}
