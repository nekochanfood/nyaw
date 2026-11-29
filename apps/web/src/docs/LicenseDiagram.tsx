import type { Locale } from "@/i18n/config";

import enDark from "../../license-diagram/images/license-en-dark.svg?url";
import enLight from "../../license-diagram/images/license-en-light.svg?url";
import jaDark from "../../license-diagram/images/license-ja-dark.svg?url";
import jaLight from "../../license-diagram/images/license-ja-light.svg?url";

const SOURCES = { en: [enLight, enDark], ja: [jaLight, jaDark] } satisfies Record<Locale, string[]>;

/**
 * ライセンスの構成図（license-diagram/ が生成する）。テーマに合わせた画像を、ロゴと同じく両方描画して CSS で
 * 切り替える。表示しないほうの画像は、遅延読み込みにして取得させない
 */
export function LicenseDiagram({ locale, alt }: { locale: Locale; alt: string }) {
  const [light, dark] = SOURCES[locale];
  const shared = { width: 840, height: 624, loading: "lazy" } as const;
  return (
    <>
      <img {...shared} alt={alt} src={light} className="h-auto w-full dark:hidden" />
      <img {...shared} alt={alt} src={dark} className="hidden h-auto w-full dark:block" />
    </>
  );
}
