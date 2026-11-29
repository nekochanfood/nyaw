import { createFileRoute } from "@tanstack/react-router";

import { translate } from "@/i18n/index";
import { pageTitle, seo } from "@/seo";

export const Route = createFileRoute("/$locale/support")({
  head: ({ match }) => {
    const { locale, origin } = match.context;
    return seo({
      origin,
      locale,
      path: "/support",
      title: pageTitle(translate(locale, "meta", "support_title")),
      description: translate(locale, "meta", "support_description"),
    });
  },
  component: SupportPage,
});

/** サポートのページ。中身はまだない */
function SupportPage() {
  return null;
}
