import { useEffect, useRef } from "react";

/**
 * 標準ページで、スクロールしたコンテンツが帯の内側上端で急に途切れないよう背景色へ
 * フェードさせる（`styles.css` の `.scroll-fade`）。本文カードの幅に収める（About のカードは横をクリッピングしないため画面幅にしない）
 */
export function ScrollFade() {
  const fade = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = fade.current;
    if (!el) return;
    const motion = matchMedia("(prefers-reduced-motion: reduce)");
    const update = () => {
      el.style.opacity = motion.matches ? "0" : String(Math.min(1, Math.max(0, scrollY / 48)));
    };
    update();
    window.addEventListener("scroll", update, { passive: true });
    motion.addEventListener("change", update);
    return () => {
      window.removeEventListener("scroll", update);
      motion.removeEventListener("change", update);
    };
  }, []);

  return (
    <div aria-hidden className="pointer-events-none sticky top-(--frame-top) z-10 h-0 w-full">
      <div ref={fade} className="scroll-fade h-16 md:h-24" />
    </div>
  );
}
