import { animate, stagger } from "animejs";
import { useLayoutEffect, useRef, useState } from "react";

import { reducedMotion } from "@/motion/reducedMotion";
import { useLoadingDone } from "@/layout/Loading";
import { MobileMenu } from "@/layout/MobileMenu";

/**
 * 上辺の帯（styles.css の --frame-top）に載せる、メニューのボタンだけのヘッダー。面は持たず、帯の色がそのまま見える。
 * ページへのリンク、GitHub、言語、テーマはすべてメニューに入れる
 */
export function Header() {
  const ref = useRef<HTMLElement>(null);
  const loaded = useLoadingDone();
  const [menuOpen, setMenuOpen] = useState(false);

  // 読み込み画面が消えたら、ページのフェードイン（PageTransition）に少し遅れて、ボタンが上から降りてくる
  useLayoutEffect(() => {
    const el = ref.current;
    if (!loaded || !el || reducedMotion()) return;
    // 登場が終わったら、ボタンを隠す CSS（styles.css の .motion）を外す
    const ready = () => (document.documentElement.dataset.headerReady = "");
    const anim = animate(el.querySelectorAll("[data-header-item]"), {
      opacity: [0, 1],
      y: [-32, 0],
      duration: 800,
      delay: stagger(50, { start: 300 }),
      ease: "out(3)",
      onComplete: ready,
    });
    return () => {
      anim.cancel();
      ready();
    };
  }, [loaded]);

  return (
    <header
      ref={ref}
      className="frame-x sticky top-0 z-(--layer-header) flex h-(--frame-top) items-center"
    >
      <div data-header-item>
        <MobileMenu open={menuOpen} setOpen={setMenuOpen} />
      </div>
    </header>
  );
}
