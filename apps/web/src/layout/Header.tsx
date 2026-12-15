import { animate } from "animejs";
import { useLayoutEffect, useRef, useState } from "react";

import { reducedMotion } from "@/motion/reducedMotion";
import { useLoadingDone } from "@/layout/Loading";
import { MobileMenu } from "@/layout/MobileMenu";

/** 登場の始めの位置（左上へ離れる距離。px）と大きさ。styles.css の .motion の隠し方と合わせる */
const ENTER_SHIFT = 100;
const ENTER_SCALE = 0.2;

/**
 * メニューのボタンだけのヘッダー。本文のカードの左上の角をえぐった所（CornerNotch）の中心にボタンを置く。
 * ページへのリンク、GitHub、言語、テーマはすべてメニューに入れる
 */
export function Header() {
  const ref = useRef<HTMLElement>(null);
  const loaded = useLoadingDone();
  const [menuOpen, setMenuOpen] = useState(false);

  // 読み込み画面が消えたら、ページのフェードイン（PageTransition）に少し遅れて、ボタンが小さい姿で左上から右下へ
  // 動きながら大きくなり、本文のカードにめり込むように現れる（少し行き過ぎて、戻る）。左上の角の凹み（CornerNotch）は、
  // ボタンと同じ中心を軸に、同じ動きで一体として入ってくる。凹みの形は変えない
  useLayoutEffect(() => {
    const el = ref.current;
    if (!loaded || !el || reducedMotion()) return;
    const targets = [
      ...el.querySelectorAll<HTMLElement>("[data-header-item]"),
      ...document.querySelectorAll<SVGElement>("[data-notch]"),
    ];
    // 登場が終わったら、動きの前に隠す CSS（styles.css の .motion）を外し、置いた値を戻す
    const ready = () => {
      document.documentElement.dataset.headerReady = "";
      for (const target of targets) target.style.transform = "";
    };
    const progress = { value: 0 };
    const anim = animate(progress, {
      value: 1,
      duration: 800,
      delay: 300,
      ease: "outBack(1.2)",
      onUpdate: () => {
        const p = progress.value;
        // 位置は行き過ぎない（行き過ぎると、凹みが角からずれて、カードの縁に隙間が出る）。大きさだけが少し行き過ぎる
        const shift = -ENTER_SHIFT * (1 - Math.min(p, 1));
        const scale = ENTER_SCALE + (1 - ENTER_SCALE) * p;
        for (const target of targets) {
          target.style.transform = `translate(${shift}px, ${shift}px) scale(${scale})`;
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
