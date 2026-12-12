import { useEffect, useRef } from "react";

/**
 * 帯と同じ色の地のページ（機能、ダウンロード）で、スクロールした中身が帯の内側の上端で急に切れないよう、帯の色へ
 * 溶かす（styles.css の .scroll-fade）。帯は上辺だけになる（[data-frame-band]）ので、画面の幅いっぱいに掛ける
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
    <div
      aria-hidden
      className="pointer-events-none sticky top-(--frame-top) z-10 ml-[calc(50%-50vw)] h-0 w-screen"
    >
      <div ref={fade} className="scroll-fade h-16 md:h-24" />
    </div>
  );
}
