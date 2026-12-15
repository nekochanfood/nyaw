import type { Locale } from "@/i18n/config";

// 言語ごとの画像（license-<言語>-<テーマ>.svg）。license-diagram/build.mjs が言語の一覧から生成する
const images = import.meta.glob<string>("../../license-diagram/images/license-*-*.svg", {
  eager: true,
  query: "?url",
  import: "default",
});
const image = (locale: Locale) =>
  images[`../../license-diagram/images/license-${locale}-light.svg`];

/**
 * ライセンスの構成図（license-diagram/ が生成する）。画像は遅延読み込みにする
 */
export function LicenseDiagram({ locale, alt }: { locale: Locale; alt: string }) {
  return (
    <img
      width={840}
      height={624}
      loading="lazy"
      alt={alt}
      src={image(locale)}
      className="h-auto w-full"
    />
  );
}
