import fullLight from "@assets/logos/Logo_Full_Light.svg?url";
import miniLight from "@assets/logos/Logo_Mini_Light.svg?url";
import { cx } from "@/ui/variants";

const SOURCES = { full: fullLight, mini: miniLight } as const;

/**
 * ロゴ。
 * `mini` は名前のない小さなロゴ。
 */
export function Logo({ kind = "full", className }: { kind?: "full" | "mini"; className?: string }) {
  return (
    <img
      src={SOURCES[kind]}
      alt="nyaw"
      draggable={false}
      className={cx("select-none", className)}
    />
  );
}
