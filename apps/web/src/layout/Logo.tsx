import fullDark from "@assets/logos/Logo_Full_Dark.svg?url";
import fullLight from "@assets/logos/Logo_Full_Light.svg?url";
import miniDark from "@assets/logos/Logo_Mini_Dark.svg?url";
import miniLight from "@assets/logos/Logo_Mini_Light.svg?url";
import { cx } from "@/ui/variants";

const SOURCES = { full: [fullLight, fullDark], mini: [miniLight, miniDark] } as const;

/**
 * ロゴ。
 * `mini` は名前のない小さなロゴ。
 */
export function Logo({
  kind = "full",
  onOuter,
  className,
}: {
  kind?: "full" | "mini";
  /** 外枠の黒の上に置く（暗い面の上で見える色のロゴにする） */
  onOuter?: boolean;
  className?: string;
}) {
  return (
    <img
      src={SOURCES[kind][onOuter ? 1 : 0]}
      alt="nyaw"
      draggable={false}
      className={cx("select-none", className)}
    />
  );
}
