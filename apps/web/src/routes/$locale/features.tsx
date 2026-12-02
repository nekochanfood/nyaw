import { createFileRoute, Link } from "@tanstack/react-router";
import type { CSSProperties, ReactNode } from "react";

import { translate, useLocale, useT } from "@/i18n/index";
import { pageTitle, seo } from "@/seo";
import { buttonClass, cx, textClass } from "@/ui/variants";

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

type Size = { width: number; height: number };

/** 書き出した絵の画素の大きさ（apps/nyaw の GPU テスト `site`） */
const PANEL: Size = { width: 2048, height: 1536 };
const BAR: Size = { width: 2048, height: 236 };
const WRIST: Size = { width: 896, height: 896 };
/** 手首の文字盤。種類ごとに 1 つ */
const FACES = [
  { design: "dots", face: "standard" },
  { design: "flip", face: "digital" },
  { design: "dress", face: "analog" },
] as const;

/**
 * 機能のページ。機能を 1 つずつ縦に並べ、スクロールに合わせて絵を組み立てる（features.css）。絵はアプリの画面を
 * 書き出したもの（AGENT.md の「アプリのキャプチャ」）
 */
function FeaturesPage() {
  const t = useT("features");
  const locale = useLocale();
  return (
    <>
      <header className="flex min-h-[60svh] flex-col items-center justify-center gap-4 p-(--content-pad-x) text-center">
        <h1 className="max-w-3xl text-4xl font-bold tracking-tight text-balance sm:text-6xl">
          {t("title")}
        </h1>
        <p className="max-w-xl text-lg text-pretty text-neutral-text-low">{t("lead")}</p>
      </header>
      <Feature title={t("mirroring_title")} body={t("mirroring_body")}>
        <Docked panel="mirroring" />
      </Feature>
      <Feature title={t("notifications_title")} body={t("notifications_body")}>
        <Docked panel="notifications" />
      </Feature>
      <Feature title={t("wrist_title")} body={t("wrist_body")} long>
        <div className="feature-fit feature-faces grid" style={fit(WRIST, 30)}>
          {FACES.map(({ design, face }) => (
            <figure key={design} className="feature-face flex flex-col gap-2">
              <Shot name={`wrist-${design}`} size={WRIST} />
              <figcaption className="text-center text-sm font-medium text-neutral-text-low">
                {t(face)}
              </figcaption>
            </figure>
          ))}
        </div>
      </Feature>
      <div className="flex justify-center p-(--content-pad-x) pb-24">
        <Link
          to="/$locale/download"
          params={{ locale }}
          className={buttonClass({ variant: "solid", size: "md" })}
        >
          {t("download")}
        </Link>
      </div>
    </>
  );
}

/**
 * 機能 1 つ分の区画。スクロールする間、画面に留まる舞台（`feature-stage`）に見出しと絵を載せる。`long` は
 * 留まる距離を延ばす（絵を何枚も切り替えるとき）
 */
function Feature({
  title,
  body,
  long,
  children,
}: {
  title: string;
  body: string;
  long?: boolean;
  children: ReactNode;
}) {
  return (
    <section className={cx("feature", long && "feature-long")}>
      <div className="feature-stage flex flex-col items-center gap-8 px-(--content-pad-x) py-10">
        <div className="feature-text flex max-w-xl flex-col gap-3 text-center">
          <h2 className={textClass("section")}>{title}</h2>
          <p className="text-pretty text-neutral-text-low">{body}</p>
        </div>
        <div className="feature-room grid min-h-0 w-full grow place-items-center">{children}</div>
      </div>
    </section>
  );
}

/** バーの上に画面が付いた姿。バーが先に出て、画面がその上に付く */
function Docked({ panel }: { panel: string }) {
  return (
    <div
      className="feature-fit flex flex-col"
      style={fit({ width: PANEL.width, height: PANEL.height + BAR.height }, 64)}
    >
      <Shot name={panel} size={PANEL} className="feature-dock" />
      <Shot name={`${panel}-bar`} size={BAR} className="feature-bar" />
    </div>
  );
}

/** 縦横比 `size` の絵を、置き場所（`feature-room`）に収まる最大の幅で置く。幅の上限は `max` rem */
const fit = (size: Size, max: number) =>
  ({ "--ratio": size.width / size.height, "--max": `${max}rem` }) as CSSProperties;

/** アプリの画面の絵。テーマに合わせてライトとダークを切り替える。説明は見出しと本文が持つので、絵は読み上げない */
function Shot({ name, size, className }: { name: string; size: Size; className?: string }) {
  const locale = useLocale();
  const img = (theme: "light" | "dark", visibility: string) => (
    <img
      src={`/features/${theme}-${locale}/${name}.png`}
      alt=""
      width={size.width}
      height={size.height}
      loading="lazy"
      decoding="async"
      className={cx("h-auto w-full", visibility)}
    />
  );
  return (
    <div className={className}>
      {img("light", "dark:hidden")}
      {img("dark", "hidden dark:block")}
    </div>
  );
}
