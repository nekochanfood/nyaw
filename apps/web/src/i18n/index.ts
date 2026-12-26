import { useParams } from "@tanstack/react-router";

import type source from "@locale/en/web.json";
import { defaultLocale, isLocale, type Locale } from "@/i18n/config";

/** 型は、元の言語（locales/languages.json の `source`）の文言から決まる。いまの元の言語は英語 */
export type Messages = typeof source;
export type Namespace = keyof Messages;

const files = import.meta.glob<Messages>("@locale/*/web.json", {
  eager: true,
  import: "default",
});

/** 言語ごとの文言。言語を足すときは、locales/<言語>/web.json を置く */
export const messages: Record<Locale, Messages> = Object.fromEntries(
  Object.entries(files).map(([path, texts]) => [path.split("/").at(-2), texts]),
);

/** `{name}` を `vars` の値で置き換える。訳がなければ英語、英語にもなければキーを返す */
export function translate<N extends Namespace>(
  locale: Locale,
  ns: N,
  key: keyof Messages[N] & string,
  vars: Record<string, string | number> = {},
) {
  const text: string =
    (messages[locale]?.[ns] as Record<string, string> | undefined)?.[key] ??
    (messages[defaultLocale]![ns] as Record<string, string>)[key] ??
    key;
  return text.replace(/\{(\w+)\}/g, (all, name: string) => String(vars[name] ?? all));
}

/** URL 先頭の言語コード。言語プレフィックスのないページ（404など）では既定の言語を返す */
export function useLocale(): Locale {
  const { locale } = useParams({ strict: false });
  return isLocale(locale) ? locale : defaultLocale;
}

export function useT<N extends Namespace>(ns: N) {
  const locale = useLocale();
  return (key: keyof Messages[N] & string, vars?: Record<string, string | number>) =>
    translate(locale, ns, key, vars);
}
