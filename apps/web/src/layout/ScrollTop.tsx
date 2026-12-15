import { ArrowUp } from "@phosphor-icons/react/dist/csr/ArrowUp";
import { animate } from "animejs";
import { useEffect, useRef } from "react";

import { useT } from "@/i18n/index";
import { NOTCH_FILLET, NOTCH_GAP, notchPath } from "@/layout/CornerNotch";
import { reducedMotion } from "@/motion/reducedMotion";
import { scrollToTop } from "@/motion/useSmoothScroll";
import { buttonClass } from "@/ui/variants";

/** 出る前の位置（右下へ離れる距離。px）と大きさ */
const SHIFT = 100;
const SCALE = 0.2;
/** 出入りの長さ（ms）と、ページの先頭へ戻る長さ（ms） */
const IN_MS = 700;
const OUT_MS = 450;
const TOP_MS = 900;
/** 画面の高さのこの割合より下へスクロールしたら出す */
const SHOW_AT = 0.5;

/**
 * 本文のカードの右下の角に置く、ページの先頭へ戻るボタン。スクロールすると、右下の外側から左上へ動きながら大きくなり、
 * カードにめり込むように現れる。左上のメニューのボタン（Header）と同じ作りで、動くのはボタンだけ。右下の角の凹み
 * （CornerNotch）は定位置のまま、ボタンの今の位置と大きさから曲線を毎フレーム計算し直す。
 * 動きは、大きさは行き過ぎない曲線（circ）、位置は行き過ぎる曲線（back）にする（消えるときは、どちらも逆向き）
 */
export function ScrollTop() {
  const t = useT("nav");
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const notches = [...document.querySelectorAll<SVGElement>('[data-notch="bottom-right"]')].map(
      (notch) => ({
        notch,
        path: notch.querySelector("path")!,
        button: Number(notch.dataset.button),
      }),
    );
    // move: 位置（0 で右下の外、1 で定位置）、scale: 大きさ（0 で SCALE、1 で元の大きさ）
    const state = { move: 0, scale: 0 };
    const draw = () => {
      const { move, scale } = state;
      const shift = SHIFT * (1 - move);
      const size = SCALE + (1 - SCALE) * scale;
      const hidden = move <= 0 && scale <= 0;
      el.style.visibility = hidden ? "hidden" : "";
      el.style.transform = `translate(${shift}px, ${shift}px) scale(${size})`;
      for (const { notch, path, button } of notches) {
        notch.style.opacity = hidden ? "0" : "1";
        if (hidden) continue;
        // 右下の角からの距離で考える。ボタンの中心は、定位置から shift だけ角へ近づく
        const rest = button / 2 + NOTCH_GAP;
        const center = rest - shift;
        const radius = (button / 2) * size + NOTCH_GAP;
        const fillet = NOTCH_FILLET * Math.min(Math.max(center / rest, 0), 1);
        path.setAttribute("d", notchPath(center, radius, fillet));
      }
    };
    draw();

    let shown = false;
    let anim: ReturnType<typeof animate> | undefined;
    const set = (show: boolean) => {
      if (show === shown) return;
      shown = show;
      anim?.cancel();
      const to = show ? 1 : 0;
      if (reducedMotion()) {
        state.move = state.scale = to;
        return draw();
      }
      anim = animate(state, {
        move: { to, ease: show ? "outBack(1.4)" : "inBack(1.4)" },
        scale: { to, ease: show ? "outCirc" : "inCirc" },
        duration: show ? IN_MS : OUT_MS,
        onUpdate: draw,
        onComplete: draw,
      });
    };
    const check = () => set(window.scrollY > window.innerHeight * SHOW_AT);
    check();
    window.addEventListener("scroll", check, { passive: true });
    return () => {
      window.removeEventListener("scroll", check);
      anim?.cancel();
    };
  }, []);

  return (
    <div className="frame-x pointer-events-none fixed inset-x-0 top-(--frame-top) bottom-(--frame-gutter) z-(--layer-header)">
      <div
        ref={ref}
        style={{ visibility: "hidden" }}
        className="pointer-events-auto absolute right-[calc(var(--notch-center)-var(--notch-button)/2)] bottom-[calc(var(--notch-center)-var(--notch-button)/2)]"
      >
        <button
          type="button"
          aria-label={t("top")}
          onClick={() => scrollToTop(TOP_MS)}
          className={buttonClass({ variant: "fixed", size: "iconXl" })}
        >
          <ArrowUp weight="bold" className="size-5 md:size-6" />
        </button>
      </div>
    </div>
  );
}
