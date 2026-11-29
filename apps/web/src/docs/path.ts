import { isLocale } from "@/i18n/config";

/** `/<言語>/docs` とその下のパスか */
export function isDocsPath(pathname: string) {
  const [, locale, section] = pathname.split("/");
  return isLocale(locale) && section === "docs";
}

/** ルートの splat（`installation`、`guides/setup/`）をページの slugs にする */
export const toSlugs = (splat: string | undefined) => (splat ?? "").split("/").filter(Boolean);
