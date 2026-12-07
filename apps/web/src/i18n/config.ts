import languages from "@locale/languages.json";

/** 対応している言語。一覧は locales/languages.json にあり、ここには書かない */
export const locales: readonly string[] = languages.languages.map((language) => language.code);

export type Locale = string;

/** 翻訳の元になる言語。ほかの言語に訳がないときは、この言語を使う */
export const defaultLocale: Locale = languages.source;

/** 言語を、その言語自身での名前にする。言語メニューに並べる */
export const nativeNames: Record<Locale, string> = Object.fromEntries(
  languages.languages.map((language) => [language.code, language.name]),
);

/** 言語メニューで選んだ言語。次にルート（`/`）を開いたときの振り分けに使う */
export const LOCALE_COOKIE = "locale";

export function isLocale(value: string | undefined | null): value is Locale {
  return !!value && locales.includes(value);
}

/** cookie、次に Accept-Language の順に、対応している言語を選ぶ */
export function negotiateLocale(
  cookieHeader: string | null,
  acceptLanguage: string | null,
): Locale {
  const cookie = cookieHeader
    ?.split(";")
    .map((part) => part.trim())
    .find((part) => part.startsWith(`${LOCALE_COOKIE}=`))
    ?.slice(LOCALE_COOKIE.length + 1);
  if (isLocale(cookie)) return cookie;
  // q を省いた言語は 1。同じ優先度ならヘッダーの並び順を使う。
  let preferred = defaultLocale;
  let bestQuality = 0;
  for (const entry of (acceptLanguage ?? "").split(",")) {
    const [tag, ...parameters] = entry.split(";");
    const lang = tag?.trim().toLowerCase().split("-")[0];
    if (!isLocale(lang)) continue;
    const weight = parameters[0]?.trim().match(/^q=(0(?:\.\d{0,3})?|1(?:\.0{0,3})?)$/i)?.[1];
    if (parameters.length > 1 || (parameters.length === 1 && weight === undefined)) continue;
    const quality = weight === undefined ? 1 : Number(weight);
    if (quality > bestQuality) {
      preferred = lang;
      bestQuality = quality;
    }
  }
  return preferred;
}

/** `/ja/download` の言語の部分を `locale` に替える。言語のないパスには前に付ける */
export function switchLocale(pathname: string, locale: Locale) {
  const [, first, ...rest] = pathname.split("/");
  const tail = isLocale(first) ? rest : [first, ...rest];
  return `/${[locale, ...tail].filter(Boolean).join("/")}`;
}
