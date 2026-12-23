import { ArrowUpRightIcon } from "@phosphor-icons/react/dist/csr/ArrowUpRight";
import { HeartIcon } from "@phosphor-icons/react/dist/csr/Heart";
import { createFileRoute } from "@tanstack/react-router";

import { translate, useT } from "@/i18n/index";
import { pageTitle, seo } from "@/seo";
import { ButtonAnchor } from "@/ui/Button";

export const Route = createFileRoute("/$locale/donate")({
  head: ({ match }) => {
    const { locale, origin } = match.context;
    return seo({
      origin,
      locale,
      path: "/donate",
      title: pageTitle(translate(locale, "meta", "donate_title")),
      description: translate(locale, "meta", "donate_description"),
    });
  },
  component: DonatePage,
});

function DonatePage() {
  const t = useT("donate");
  return (
    <div className="mx-auto flex max-w-2xl grow flex-col items-center justify-center px-5 py-24 text-center">
      <HeartIcon aria-hidden weight="fill" className="size-28 text-accent md:size-36" />
      <h1 className="mt-6 text-3xl font-bold text-balance md:text-5xl">{t("heading")}</h1>
      <p className="mt-5 text-lg leading-relaxed text-pretty md:text-xl">{t("body")}</p>
      <ButtonAnchor
        href="https://github.com/sponsors/nekochanfood"
        variant="solid"
        size="xl"
        className="mt-8 max-w-full"
      >
        {t("action")}
        <ArrowUpRightIcon aria-hidden weight="bold" className="size-5 shrink-0" />
      </ButtonAnchor>
      <p className="mt-4 text-sm text-balance text-neutral-text-low">{t("note")}</p>
    </div>
  );
}
