import { HeartIcon } from "@phosphor-icons/react/dist/csr/Heart";
import { createFileRoute } from "@tanstack/react-router";

import { translate, useT } from "@/i18n/index";
import { ActionPage } from "@/layout/ActionPage";
import { pageTitle, seo } from "@/seo";
import { ExternalLink } from "@/ui/ExternalLink";
import { buttonClass } from "@/ui/variants";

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
    <ActionPage
      icon={
        // アイコンの図形は枠の左端から 6.25% 内側にあるので、左に寄せるときはその分だけずらして見出しとそろえる
        <HeartIcon
          aria-hidden
          weight="fill"
          className="size-28 text-accent md:size-36 @4xl:-translate-x-[6.25%]"
        />
      }
      title="Help keep nyaw free"
      summary={t("body")}
      actions={
        <ExternalLink
          href="https://github.com/sponsors/nekochanfood"
          data-ripple
          className={buttonClass({ variant: "solid", size: "xl", className: "max-w-full" })}
        >
          {t("action")}
        </ExternalLink>
      }
    />
  );
}
