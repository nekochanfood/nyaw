import { ArrowSquareOut } from "@phosphor-icons/react/dist/csr/ArrowSquareOut";
import type { ComponentProps } from "react";

import { useT } from "@/i18n/index";

/**
 * サイトの外へのリンク。新しいタブで開き、そのことを示すアイコンを末尾に付ける。外部へのリンクはすべてこれで書く
 * （サイト内は `<Link>`、ファイルのダウンロードはページを離れないので `<a>`）
 */
export function ExternalLink({
  iconClass,
  children,
  ...props
}: ComponentProps<"a"> & { iconClass?: string }) {
  const t = useT("nav");
  return (
    <a target="_blank" rel="noopener" {...props}>
      {children}
      <span className={iconClass}>
        {/* 単語結合子（U+2060）で、アイコンだけが次の行へ折り返すのを防ぐ */}
        {"\u2060"}
        <ArrowSquareOut alt={t("new_tab")} weight="bold" className="inline align-[-0.125em]" />
      </span>
    </a>
  );
}
