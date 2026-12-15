import { animate } from "animejs";
import { useLayoutEffect, useRef, useState } from "react";

import { reducedMotion } from "@/motion/reducedMotion";
import { useLoadingDone } from "@/layout/Loading";
import { MobileMenu } from "@/layout/MobileMenu";

/**
 * メニューのボタンだけのヘッダー。本文のカードの左上の角をえぐった所（CornerNotch）の中心にボタンを置く。
 * ページへのリンク、GitHub、言語、テーマはすべてメニューに入れる
 */
export function Header() {
  const ref = useRef<HTMLElement>(null);
  const loaded = useLoadingDone();
  const [menuOpen, setMenuOpen] = useState(false);

  // 読み込み画面が消えたら、ページのフェードイン（PageTransition）に少し遅れて、ボタンが中心から大きくなって現れる
  // （少し行き過ぎて弾む）。左上の角の凹み（CornerNotch）は、ボタンの中心を軸に、ボタンの大きさに連動して広がる
  // （弾まず、元の大きさで止まる）
  useLayoutEffect(() => {
    const el = ref.current;
    if (!loaded || !el || reducedMotion()) return;
    const buttons = [...el.querySelectorAll<HTMLElement>("[data-header-item]")];
    const notches = [...document.querySelectorAll<SVGElement>("[data-notch]")];
    // 登場が終わったら、動きの前に隠す CSS（styles.css の .motion）を外し、置いた大きさを戻す
    const ready = () => {
      document.documentElement.dataset.headerReady = "";
      for (const target of [...buttons, ...notches]) target.style.transform = "";
    };
    const size = { scale: 0 };
    const anim = animate(size, {
      scale: 1,
      duration: 700,
      delay: 300,
      ease: "outBack(1.4)",
      onUpdate: () => {
        for (const button of buttons) button.style.transform = `scale(${size.scale})`;
        for (const notch of notches) notch.style.transform = `scale(${Math.min(size.scale, 1)})`;
      },
      onComplete: ready,
    });
    return () => {
      anim.cancel();
      ready();
    };
  }, [loaded]);

  return (
    <header ref={ref} className="frame-x sticky top-0 z-(--layer-header) h-(--frame-top)">
      <div
        data-header-item
        className="absolute top-[calc(var(--frame-top)+var(--notch-center)-var(--notch-button)/2)] left-[calc(var(--notch-center)-var(--notch-button)/2)]"
      >
        <MobileMenu open={menuOpen} setOpen={setMenuOpen} />
      </div>
    </header>
  );
}
