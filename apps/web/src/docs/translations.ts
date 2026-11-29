import type { Translations } from "fumadocs-ui/i18n";

import type { Locale } from "@/i18n/config";
import { translate } from "@/i18n/index";

/**
 * fumadocs-ui の部品の文言。キーは fumadocs-ui が定める名前で、訳は locale/ に置く。
 * このサイトが使う部品の分だけを渡す（検索とテーマの切り替えは使わない）
 */
export function docsTranslations(locale: Locale): Partial<Translations> {
  const t = (key: Parameters<typeof translate<"docs">>[2]) => translate(locale, "docs", key);
  return {
    "Next Page(pagination)": t("next"),
    "Previous Page(pagination)": t("previous"),
    "Copy Text(code block)(aria-label)": t("copy_code"),
    "Copied Text(code block)(aria-label)": t("copied_code"),
    "Copy Anchor Link(heading anchor)(aria-label)": t("copy_anchor"),
    "Copied Anchor Link(heading anchor)(aria-label)": t("copied_anchor"),
    "Skip to Content(skip link)": translate(locale, "nav", "skip"),
  };
}
