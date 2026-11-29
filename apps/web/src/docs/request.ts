import { isLocale, type Locale } from "@/i18n/config";

export type DocsRequest = { locale: Locale; slugs: string[] };

/** サーバー関数の入力を検査する。サーバー関数は直接呼び出せるので、型の宣言は信用しない */
export function parseDocsRequest(input: DocsRequest): DocsRequest {
  const { locale, slugs } = (input ?? {}) as Partial<Record<keyof DocsRequest, unknown>>;
  if (
    typeof locale !== "string" ||
    !isLocale(locale) ||
    !Array.isArray(slugs) ||
    !slugs.every((slug) => typeof slug === "string")
  ) {
    throw new Error("invalid docs request");
  }
  return { locale, slugs };
}
