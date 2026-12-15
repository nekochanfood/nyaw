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
  // （少し行き過ぎて弾む）。左上の角の凹み（CornerNotch）は、ボタンがカードにめり込むように、ボタンの中心から円形に広がる。
  // 凹みの形そのものは縮めない。広がる円の半径は、凹みの輪をボタンと同じ比率で縮めた値から始め、円が輪に届いたあと、
  // 左辺と上辺へ伸びる部分を出しながら、形の端まで届く
  useLayoutEffect(() => {
    const el = ref.current;
    if (!loaded || !el || reducedMotion()) return;
    const buttons = [...el.querySelectorAll<HTMLElement>("[data-header-item]")];
    const notches = [...document.querySelectorAll<SVGElement>("[data-notch]")].map((notch) => {
      const [center, ring, reach] = ["center", "ring", "reach"].map((key) =>
        Number(notch.dataset[key]),
      );
      return { notch, center, ring, reach };
    });
    // 登場が終わったら、動きの前に隠す CSS（styles.css の .motion）を外し、置いた値を戻す
    const ready = () => {
      document.documentElement.dataset.headerReady = "";
      for (const button of buttons) button.style.transform = "";
      for (const { notch } of notches) notch.style.clipPath = "";
    };
    const size = { scale: 0 };
    const anim = animate(size, {
      scale: 1,
      duration: 700,
      delay: 300,
      ease: "outBack(1.4)",
      onUpdate: () => {
        const s = size.scale;
        for (const button of buttons) button.style.transform = `scale(${s})`;
        for (const { notch, center, ring, reach } of notches) {
          // 輪の半径（ボタンの半径 + 空き）をボタンと同じ比率で縮めた円は、いつもボタンを内側に含む
          const radius = ring * s + (reach - ring) * Math.min(s, 1) ** 2;
          notch.style.clipPath = `circle(${radius}px at ${center}px ${center}px)`;
        }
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
