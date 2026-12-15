import { ArrowUp } from "@phosphor-icons/react/dist/csr/ArrowUp";
import { useEffect, useRef } from "react";

import { useT } from "@/i18n/index";
import { CornerSlot } from "@/layout/CornerSlot";
import { cornerMotion } from "@/layout/cornerMotion";
import { scrollToTop } from "@/motion/useSmoothScroll";
import { buttonClass } from "@/ui/variants";

/** ページの先頭へ戻る長さ（ms） */
const TOP_MS = 900;
/** 画面の高さのこの割合より下へスクロールしたら出す */
const SHOW_AT = 0.5;

/**
 * 本文のカードの右下の角に置く、ページの先頭へ戻るボタン。スクロールすると現れ、先頭へ戻るとしまう。
 * 出入りの動きは、左上のメニューのボタン（Header）と同じ（cornerMotion）
 */
export function ScrollTop() {
  const t = useT("nav");
  const slot = useRef<HTMLDivElement>(null);
  const label = useRef<HTMLSpanElement>(null);

  useEffect(() => {
    if (!slot.current) return;
    const motion = cornerMotion("bottom-right", slot.current, {
      label: label.current ?? undefined,
    });
    const check = () => motion.set(window.scrollY > window.innerHeight * SHOW_AT);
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
      // 幅はボタンの大きさに、伸びた分（--extend。cornerMotion）を足す。大きさの変化の軸は、角の側の円の中心
      className="w-[calc(var(--notch-button)+var(--extend,0px))]"
      style={{ visibility: "hidden", transformOrigin: "calc(100% - var(--notch-button) / 2) 50%" }}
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
          ref={label}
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
