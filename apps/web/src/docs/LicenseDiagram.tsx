import type { Locale } from "@/i18n/config";

// 言語ごとの画像（license-<言語>-<テーマ>.svg）。license-diagram/build.mjs が言語の一覧から生成する
const images = import.meta.glob<string>("../../license-diagram/images/license-*-*.svg", {
  eager: true,
  query: "?url",
  import: "default",
});
const image = (locale: Locale, mode: "light" | "dark") =>
  images[`../../license-diagram/images/license-${locale}-${mode}.svg`];

/**
 * ライセンスの構成図（license-diagram/ が生成する）。テーマに合わせた画像を、ロゴと同じく両方描画して CSS で
 * 切り替える。表示しないほうの画像は、遅延読み込みにして取得させない
 */
export function LicenseDiagram({ locale, alt }: { locale: Locale; alt: string }) {
  const [light, dark] = [image(locale, "light"), image(locale, "dark")];
  const shared = { width: 840, height: 624, loading: "lazy" } as const;
  return (
    <>
      <img {...shared} alt={alt} src={light} className="h-auto w-full dark:hidden" />
      <img {...shared} alt={alt} src={dark} className="hidden h-auto w-full dark:block" />
    </>
  );
}
