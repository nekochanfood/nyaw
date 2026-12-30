import languages from "@locale/languages.json";

const languageEntries = languages.languages as readonly {
  code: string;
  name: string;
  aliases?: readonly string[];
}[];

/** 対応している言語。一覧は locales/languages.json にあり、ここには書かない */
export const locales: readonly string[] = languageEntries.map((language) => language.code);

export type Locale = string;

/** 翻訳の元になる言語。ほかの言語に訳がないときは、この言語を使う */
export const defaultLocale: Locale = languages.source;

/** 言語を、その言語自身での名前にする。言語メニューに並べる */
export const nativeNames: Record<Locale, string> = Object.fromEntries(
  languageEntries.map((language) => [language.code, language.name]),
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
  // `q` を省略した言語の品質値は1。同じ優先度ならヘッダーの記述順を使う。
  let preferred = defaultLocale;
  let bestQuality = 0;
  const ranges: { lang: string; quality: number }[] = [];
  const explicit = new Set<Locale>();
  for (const entry of (acceptLanguage ?? "").split(",")) {
    const [tag, ...parameters] = entry.split(";");
    const range = tag?.trim().toLowerCase();
    const locale = range ? localeForTag(range) : undefined;
    const weight = parameters[0]?.trim().match(/^q=(0(?:\.\d{0,3})?|1(?:\.0{0,3})?)$/i)?.[1];
    if (parameters.length > 1 || (parameters.length === 1 && weight === undefined)) continue;
    const quality = weight === undefined ? 1 : Number(weight);
    if (range === "*") {
      ranges.push({ lang: "*", quality });
    } else if (locale) {
      ranges.push({ lang: locale, quality });
      explicit.add(locale);
    }
  }
  // * は明示されていない言語だけに適用する。q=0 の言語も明示されたものに含める。
  const wildcardLocale = explicit.has(defaultLocale)
    ? locales.find((locale) => !explicit.has(locale))
    : defaultLocale;
  for (const { lang, quality } of ranges) {
    const locale = lang === "*" ? wildcardLocale : lang;
    if (locale !== undefined && quality > bestQuality) {
      preferred = locale;
      bestQuality = quality;
    }
  }
  return preferred;
}

const TAG_PREFIXES = languageEntries
  .flatMap((language) =>
    [language.code, ...(language.aliases ?? [])].map((tag) => ({
      locale: language.code,
      prefix: tag.toLowerCase(),
    })),
  )
  .sort((a, b) => b.prefix.length - a.prefix.length);

/** Accept-Language の言語範囲を対応言語へ写す。`code` と `aliases` の最長プレフィックス一致（言語ごとの条件分岐は持たない） */
function localeForTag(range: string): Locale | undefined {
  const base = range.replace(/_/g, "-").split(/[.@]/)[0] ?? "";
  const normalized = base.toLowerCase();
  if (!normalized || normalized === "c" || normalized === "posix") return undefined;
  return TAG_PREFIXES.find(
    ({ prefix }) => normalized === prefix || normalized.startsWith(`${prefix}-`),
  )?.locale;
}

/** `/ja/download` の言語の部分を `locale` に替える。言語のないパスには前に付ける */
export function switchLocale(pathname: string, locale: Locale) {
  const [, first, ...rest] = pathname.split("/");
  const tail = isLocale(first) ? rest : [first, ...rest];
  return `/${[locale, ...tail].filter(Boolean).join("/")}`;
}
