import { useLayoutEffect, useRef, useState } from "react";

import { introDelay, ROW_MS } from "@/layout/cornerIntro";
import { CornerSlot } from "@/layout/CornerSlot";
import { cornerMotion } from "@/layout/cornerMotion";
import { useCorner, useMedia } from "@/layout/corners";
import { useLoadingSettled } from "@/layout/Loading";
import { MobileMenu } from "@/layout/MobileMenu";
import { RowButton } from "@/layout/RowButton";
import { reducedMotion } from "@/motion/reducedMotion";

/**
 * メニューボタンのヘッダー。本文カードの左上の角をえぐった領域（CornerNotch）にボタンを配置する。ドキュメントの狭い画面では、
 * その右にページ一覧のボタンを並べる（RowButton）。
 * ページへのリンク、GitHub、言語はすべてメニューに入れる。コンテナはビューポート上部の外枠分の高さだけを取る
 */
export function Header() {
  const slot = useRef<HTMLDivElement>(null);
  const loaded = useLoadingSettled();
  const [menuOpen, setMenuOpen] = useState(false);
  // 並べるボタンを出してよいか。登場では、メニューのボタンが出てから、右上の角より先に出す
  const [rowReady, setRowReady] = useState(false);
  const pages = useCorner("pages");
  const narrow = useMedia("(width < 48rem)");

  // 読み込み画面が消えて、本文の枠が収まったら（ランディングページでは、画面がカードの形へ縮み終えてから）、ボタンが現れる（cornerMotion）。
  // 登場が終わったら、動きの前にボタンを隠す CSS（styles.css の .motion）を外す
  useLayoutEffect(() => {
    if (!loaded || !slot.current) return;
    const root = document.documentElement;
    const ready = () => (root.dataset.headerReady = "");
    // 動きを減らす設定では登場させず、動きの前にボタンを隠す CSS だけ外す（読み込み中に設定が変わったときも、隠れたまま残さない）
    if (reducedMotion()) {
      ready();
      const row = setTimeout(() => setRowReady(true));
      return () => clearTimeout(row);
    }
    const motion = cornerMotion("top-left", slot.current);
    const delay = introDelay("top-left");
    motion.set(true, { delay, onShown: ready });
    const row = setTimeout(() => setRowReady(true), delay + ROW_MS);
    return () => {
      clearTimeout(row);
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
        row={<RowButton show={rowReady && narrow && pages !== null}>{pages}</RowButton>}
      >
        <MobileMenu open={menuOpen} setOpen={setMenuOpen} />
      </CornerSlot>
    </header>
  );
}
