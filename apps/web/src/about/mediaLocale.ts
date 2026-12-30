import { defaultLocale } from "@/i18n/config";

/** `public/wrist`・`public/scene` に撮影素材がある言語。それ以外の言語はソース言語の素材にフォールバックする */
const CAPTURED_MEDIA_LOCALES: readonly string[] = ["en", "ja"];

/** 言語別の撮影画像のディレクトリー名（`light-<locale>`）に使う言語コード */
export function mediaLocale(locale: string): string {
  return CAPTURED_MEDIA_LOCALES.includes(locale) ? locale : defaultLocale;
}
