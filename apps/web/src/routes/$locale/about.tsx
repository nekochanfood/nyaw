import { ArrowDownIcon } from "@phosphor-icons/react/dist/csr/ArrowDown";
import { HandshakeIcon } from "@phosphor-icons/react/dist/csr/Handshake";
import { HeartIcon } from "@phosphor-icons/react/dist/csr/Heart";
import { createFileRoute } from "@tanstack/react-router";
import { animate } from "animejs";
import {
  Fragment,
  type ReactNode,
  startTransition,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";

import { DashboardStage } from "@/about/DashboardStage";
import { Highlights } from "@/about/Highlights";
import { clearHandoff, ease, MORPH_MS, peekHandoff } from "@/about/handoff";
import { Platforms } from "@/about/Platforms";
import { translate, useLocale, useT } from "@/i18n/index";
import { pageVisible } from "@/layout/IntroLogo";
import { reducedMotion } from "@/motion/reducedMotion";
import { pageTitle, seo } from "@/seo";
import { ButtonLink } from "@/ui/Button";
import { ScrollFade } from "@/ui/ScrollFade";
import { cx, decorIconClass, sectionBodyClass, sectionHeadingClass } from "@/ui/variants";

export const Route = createFileRoute("/$locale/about")({
  head: ({ match }) => {
    const { locale, origin } = match.context;
    return seo({
      origin,
      locale,
      path: "/about",
      title: pageTitle(translate(locale, "meta", "about_title")),
      description: translate(locale, "meta", "about_description"),
    });
  },
  component: AboutPage,
});

/** 見出しと下へのボタンが下から出てくる時間（ms） */
const RISE_MS = 600;

/**
 * 機能紹介ページ。ファーストビューでは枠と同色の背景の前に three.js で構成したダッシュボード（`DashboardStage`）を配置し、
 * 下部に「これが nyaw です。」と詳細セクションへ移動するボタンを置く。余白はランディングページ下部の見出しとボタンに合わせる
 * （`--corner-margin-x`、`--corner-margin-y`）。ランディングページから遷移してきたときは、本文カードがパネルへ変形し、
 * 収束する頃に見出しとボタンが下から現れる。その下に詳細（`#details`）が続く
 */
function AboutPage() {
  const t = useT("about");
  // ランディングページからの引き継ぎ情報。再描画しても同じ値を保持する
  const [handoff] = useState(peekHandoff);
  useLayoutEffect(clearHandoff, []);
  // ランディングページから移ってきたときは、最初の画面の下の説明を、舞台の動きが終わるか、操作が始まって
  // から描く（動いている間に描くと、配置の計算でカードの動きが止まる）。説明は画面の外にあり、ページは最初の画面と下の帯だけで画面より
  // 高いので、後から描いても見た目は変わらない。直接開いたときは、サーバーが描いたものをそのまま使う
  const [details, setDetails] = useState(handoff === null);
  const showDetails = useCallback(() => startTransition(() => setDetails(true)), []);
  useEffect(() => {
    if (details) return;
    const listening = new AbortController();
    for (const type of ["pointerdown", "wheel", "keydown", "scroll"]) {
      window.addEventListener(type, showDetails, { passive: true, signal: listening.signal });
    }
    return () => listening.abort();
  }, [details, showDetails]);
  const bottom = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = bottom.current;
    if (!el || reducedMotion()) return;
    let cancelled = false;
    let anim: ReturnType<typeof animate> | undefined;
    // 受け渡しがなければ、ページのフェードインに合わせて出す
    void (handoff ? Promise.resolve() : pageVisible(el)).then(() => {
      if (cancelled) return;
      anim = animate(el.querySelectorAll("[data-about-item]"), {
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
      <ScrollFade />
      <section data-handoff={handoff ? "" : undefined} className="relative h-(--frame-height)">
        <DashboardStage handoff={handoff} onSettled={showDetails} />
        <div
          ref={bottom}
          className="absolute inset-x-0 bottom-0 flex items-end justify-between gap-6 px-(--corner-margin-x) pb-(--corner-margin-y)"
        >
          <h1
            data-about-item
            className="min-w-0 text-2xl leading-tight font-bold tracking-tight text-balance [word-break:auto-phrase] md:text-3xl xl:text-4xl"
          >
            {t("heading")}
          </h1>
          {/* ボタンの形は持たず、下へ動き続けるアイコンだけを見せる。押せば説明へ移る */}
          <a data-about-item href="#details" aria-label={t("more")} className="shrink-0 p-2">
            <ArrowDownIcon className="scroll-hint size-8 md:size-9" weight="bold" />
          </a>
        </div>
      </section>
      {/*
        説明。特徴のカルーセルと、信条の段落（ミッション、ビジョン、サポート）。最初の画面の下の見出しと同じ左右の余白で
        始める。跳んだときに上の帯に隠れないよう、帯の分だけ空ける
      */}
      <div
        id="details"
        className="flex scroll-mt-(--frame-top) flex-col gap-24 px-(--corner-margin-x) py-24 md:gap-32 md:py-32"
      >
        {details && <Details />}
      </div>
    </>
  );
}

/** 最初の画面の下の説明: 特徴のカルーセルと、信条の段落 */
function Details() {
  const t = useT("about");
  const locale = useLocale();
  return (
    <>
      <Highlights />
      <Statement
        id="mission"
        label="Mission"
        heading="A free & open application, now and always."
        body={t("mission_body")}
        aside={
          <HandshakeIcon
            aria-hidden
            weight="fill"
            viewBox="0 48 256 176"
            className={cx(decorIconClass, "aspect-16/11")}
          />
        }
      />
      <Statement
        id="vision"
        label="Vision"
        heading="Any environment, one application."
        body={t("vision_body")}
        // 動く OS のロゴ
        aside={<Platforms label={t("platforms")} />}
      />
      <Statement
        id="support"
        label="Support"
        heading="Help us create an application, usable and high-quality."
        body={t("support_body")}
        aside={
          <HeartIcon
            aria-hidden
            weight="fill"
            viewBox="16 40 224 192"
            className={cx(decorIconClass, "aspect-7/6")}
          />
        }
        action={
          <ButtonLink to="/$locale/donate" params={{ locale }} variant="card" size="xl">
            {t("support_more")}
          </ButtonLink>
        }
      />
    </>
  );
}

/**
 * 説明セクション（ミッション、ビジョン、サポート）。小見出し、見出し、本文で構成する。小見出しと見出しは、
 * 見た目の理由から全言語で英語に固定し、`lang="en"` を付けて英語の文字組みと読み上げを適用する。幅に余裕があれば
 * 本文を右列に置き、見出し下端から1段下げて始める。`aside` は本文の上枠に見出し下端と揃えて配置する（狭い画面では
 * 見出しと本文の間）。`action` は本文の下に配置する（幅に余裕があれば見出しの下・本文の左に、本文の1行目と揃えて配置する）
 */
function Statement({
  id,
  label,
  heading,
  body,
  aside,
  action,
}: {
  id: string;
  label: string;
  heading: string;
  body: string;
  aside?: ReactNode;
  action?: ReactNode;
}) {
  return (
    <section aria-labelledby={id} className="grid gap-x-16 gap-y-6 lg:grid-cols-2">
      <div lang="en">
        <p className="text-sm font-bold tracking-widest text-neutral-text-low uppercase">{label}</p>
        <h2 id={id} className={cx("mt-3", sectionHeadingClass)}>
          {/* カンマの後ろで必ず改行する（「A free & open application,」と「now and always.」の2行など） */}
          {heading.split(/(?<=,)\s*/).map((phrase, i) => (
            <Fragment key={i}>
              {i > 0 && <br />}
              {phrase}
            </Fragment>
          ))}
        </h2>
      </div>
      {aside && <div className="lg:col-start-2 lg:row-start-1 lg:self-end">{aside}</div>}
      <p className={cx(sectionBodyClass, "lg:col-start-2 lg:row-start-2")}>{body}</p>
      {action && <div className="lg:col-start-1 lg:row-start-2 lg:self-start">{action}</div>}
    </section>
  );
}
