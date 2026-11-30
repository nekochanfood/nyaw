import type { Locale } from "@/i18n/config";

/*
  本文の書体の指定。言語を増やすときはここに 1 項目足す（足りないと型検査が失敗する）。値は CSS の
  font-family の書き方で、その言語の標準の書体を優先する順に並べる。すべての言語に共通する先頭の Inter と
  末尾の総称ファミリーは書かない
*/
const STANDARD_FONTS: Record<Locale, string> = {
  en: 'system-ui, -apple-system, "Segoe UI", Roboto, "Helvetica Neue", Arial',
  ja: '"Hiragino Kaku Gothic ProN", "Hiragino Sans", "Noto Sans JP", "Noto Sans CJK JP", Meiryo',
};

/** `locale` の本文の書体（font-family の値） */
export const fontStack = (locale: Locale) => `Inter, ${STANDARD_FONTS[locale]}, sans-serif`;
