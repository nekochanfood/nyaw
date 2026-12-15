import { ArrowUp } from "@phosphor-icons/react/dist/csr/ArrowUp";
import { useEffect, useRef } from "react";

import { useT } from "@/i18n/index";
import { CornerSlot, STRETCH_SLOT } from "@/layout/CornerSlot";
import { cornerMotion } from "@/layout/cornerMotion";
import { scrollToTop } from "@/motion/useSmoothScroll";
import { buttonClass } from "@/ui/variants";

/** ページの先頭へ戻る長さ（ms） */
const TOP_MS = 900;
/**
 * 少しスクロールしたら出す。画面の高さのこの割合より下まで、ただし SHOW_MAX px を超えない距離。
 * 画面の半分も下げないと出ないと、本文が短くてスクロールできる量が少ないページでは、末尾まで行っても出ない
 */
const SHOW_AT = 0.2;
const SHOW_MAX = 150;

/**
 * 本文のカードの右下の角に置く、ページの先頭へ戻るボタン。スクロールすると現れ、先頭へ戻るとしまう。
 * 出入りの動きは、左上のメニューのボタン（Header）と同じ（cornerMotion）
 */
export function ScrollTop() {
  const t = useT("nav");
  const slot = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!slot.current) return;
    const motion = cornerMotion("bottom-right", slot.current);
    const check = () =>
      motion.set(window.scrollY > Math.min(window.innerHeight * SHOW_AT, SHOW_MAX));
    check();
    window.addEventListener("scroll", check, { passive: true });
    return () => {
      window.removeEventListener("scroll", check);
      motion.cancel();
    };
  }, []);

  return (
    <CornerSlot
      corner="bottom-right"
      slotRef={slot}
      className={STRETCH_SLOT["bottom-right"].className}
      style={{
        visibility: "hidden",
        transformOrigin: STRETCH_SLOT["bottom-right"].transformOrigin,
      }}
    >
      <button
        type="button"
        aria-label={t("top")}
        onClick={() => scrollToTop(TOP_MS)}
        className={buttonClass({
          variant: "fixed",
          size: "none",
          className: "flex h-12 w-full items-center justify-end overflow-hidden md:h-14",
        })}
      >
        <span
          data-corner-label
          data-label
          aria-hidden
          className="shrink-0 pr-1 pl-5 text-sm font-semibold whitespace-nowrap"
        >
          {t("top")}
        </span>
        <span data-icon className="grid size-12 shrink-0 place-items-center md:size-14">
          <ArrowUp weight="bold" className="size-5 md:size-6" />
        </span>
      </button>
    </CornerSlot>
  );
}
