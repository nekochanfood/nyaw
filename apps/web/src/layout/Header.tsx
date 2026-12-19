import { useLayoutEffect, useRef, useState } from "react";

import { CornerSlot } from "@/layout/CornerSlot";
import { cornerMotion } from "@/layout/cornerMotion";
import { useCorner, useMedia } from "@/layout/corners";
import { useLoadingSettled } from "@/layout/Loading";
import { MobileMenu } from "@/layout/MobileMenu";
import { RowButton } from "@/layout/RowButton";
import { reducedMotion } from "@/motion/reducedMotion";

/**
 * メニューのボタンのヘッダー。本文のカードの左上の角をえぐった所（CornerNotch）にボタンを置く。ドキュメントの狭い画面では、
 * その右にページの一覧のボタンを並べる（RowButton）。
 * ページへのリンク、GitHub、言語はすべてメニューに入れる。箱は、窓の上の外枠の分の高さだけを取る
 */
export function Header() {
  const slot = useRef<HTMLDivElement>(null);
  const loaded = useLoadingSettled();
  const [menuOpen, setMenuOpen] = useState(false);
  // メニューのボタンが出終わったか。並べるボタンは、そのあとに出す
  const [shown, setShown] = useState(false);
  const pages = useCorner("pages");
  const narrow = useMedia("(width < 48rem)");

  // 読み込み画面が消えて、本文の枠が収まったら（ランディングページでは、画面がカードの形へ縮み終えてから）、ボタンが現れる（cornerMotion）。
  // 登場が終わったら、動きの前にボタンを隠す CSS（styles.css の .motion）を外す
  useLayoutEffect(() => {
    if (!loaded || !slot.current) return;
    const root = document.documentElement;
    const ready = () => {
      root.dataset.headerReady = "";
      setShown(true);
    };
    // 動きを減らす設定では登場させず、動きの前にボタンを隠す CSS だけ外す（読み込み中に設定が変わったときも、隠れたまま残さない）
    if (reducedMotion()) {
      ready();
      return;
    }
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
        row={<RowButton show={shown && narrow && pages !== null}>{pages}</RowButton>}
      >
        <MobileMenu open={menuOpen} setOpen={setMenuOpen} />
      </CornerSlot>
    </header>
  );
}
