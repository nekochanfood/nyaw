import { useLayoutEffect, useRef, useState } from "react";

import { CornerSlot, STRETCH_SLOT } from "@/layout/CornerSlot";
import { cornerMotion } from "@/layout/cornerMotion";
import { useLoadingSettled } from "@/layout/Loading";
import { MobileMenu } from "@/layout/MobileMenu";
import { reducedMotion } from "@/motion/reducedMotion";

/**
 * メニューのボタンだけのヘッダー。本文のカードの左上の角をえぐった所（CornerNotch）にボタンを置く。
 * ページへのリンク、GitHub、言語、テーマはすべてメニューに入れる。箱は、窓の上の外枠の分の高さだけを取る
 */
export function Header() {
  const slot = useRef<HTMLDivElement>(null);
  const loaded = useLoadingSettled();
  const [menuOpen, setMenuOpen] = useState(false);

  // 読み込み画面が消えて、本文の枠が収まったら（ランディングページでは、画面がカードの形へ縮み終えてから）、ボタンが現れる（cornerMotion）。
  // 登場が終わったら、動きの前にボタンを隠す CSS（styles.css の .motion）を外す
  useLayoutEffect(() => {
    if (!loaded || !slot.current || reducedMotion()) return;
    const root = document.documentElement;
    const ready = () => (root.dataset.headerReady = "");
    const motion = cornerMotion("top-left", slot.current);
    motion.set(true, { delay: 300, onShown: ready });
    return () => {
      motion.settle();
      ready();
    };
  }, [loaded]);

  return (
    <header className="h-(--frame-top)">
      <CornerSlot
        corner="top-left"
        slotRef={slot}
        data-header-item
        className={STRETCH_SLOT["top-left"].className}
        style={{ transformOrigin: STRETCH_SLOT["top-left"].transformOrigin }}
      >
        <MobileMenu open={menuOpen} setOpen={setMenuOpen} />
      </CornerSlot>
    </header>
  );
}
