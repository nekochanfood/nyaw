import { useEffect } from "react";

/**
 * ページが上と下にスクロールできるかを、<html> の data-scroll-up と data-scroll-down で示す。本文の上下の端の
 * グラデーション（styles.css の .edge-fade）は、その向きにスクロールできるときだけ出す
 */
export function useScrollEdges() {
  useEffect(() => {
    const root = document.documentElement;
    // 拡大表示などでは位置が端数になるので、1px までは端とみなす
    const update = () => {
      root.toggleAttribute("data-scroll-up", window.scrollY > 1);
      root.toggleAttribute(
        "data-scroll-down",
        window.scrollY < root.scrollHeight - innerHeight - 1,
      );
    };
    // ページを移ったときや、内容を読み込んだときは、スクロールしなくても高さが変わる
    const resized = new ResizeObserver(update);
    resized.observe(document.body);
    window.addEventListener("scroll", update, { passive: true });
    window.addEventListener("resize", update);
    return () => {
      resized.disconnect();
      window.removeEventListener("scroll", update);
      window.removeEventListener("resize", update);
    };
  }, []);
}
