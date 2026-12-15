import { animate } from "animejs";
import { useLayoutEffect, useRef, useState } from "react";

import { reducedMotion } from "@/motion/reducedMotion";
import { useLoadingDone } from "@/layout/Loading";
import { NOTCH_FILLET, NOTCH_GAP, notchPath } from "@/layout/CornerNotch";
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
  // 動きながら大きくなり、本文のカードにめり込むように現れる（大きさは少し行き過ぎて、戻る）。
  // 動くのはボタンだけ。左上の角の凹み（CornerNotch）は定位置のまま、ボタンの今の位置と大きさから曲線を毎フレーム計算し直す
  useLayoutEffect(() => {
    const el = ref.current;
    if (!loaded || !el || reducedMotion()) return;
    const buttons = [...el.querySelectorAll<HTMLElement>("[data-header-item]")];
    const notches = [...document.querySelectorAll<SVGElement>('[data-notch="top-left"]')].map(
      (notch) => ({
        notch,
        path: notch.querySelector("path")!,
        button: Number(notch.dataset.button),
      }),
    );
    // 登場が終わったら、動きの前に隠す CSS（styles.css の .motion）を外し、置いた値を戻す
    const ready = () => {
      document.documentElement.dataset.headerReady = "";
      for (const button of buttons) button.style.transform = "";
      for (const { notch, path } of notches) {
        notch.style.opacity = "";
        path.setAttribute("d", path.dataset.final!);
      }
    };
    const progress = { value: 0 };
    const anim = animate(progress, {
      value: 1,
      duration: 800,
      delay: 300,
      ease: "outBack(1.2)",
      onUpdate: () => {
        const p = progress.value;
        // 位置は行き過ぎない。大きさだけが少し行き過ぎる
        const shift = -ENTER_SHIFT * (1 - Math.min(p, 1));
        const scale = ENTER_SCALE + (1 - ENTER_SCALE) * p;
        for (const button of buttons) {
          button.style.transform = `translate(${shift}px, ${shift}px) scale(${scale})`;
        }
        for (const { notch, path, button } of notches) {
          // ボタンの中心は、最後の位置（凹みの円の中心）から shift だけずれ、半径は大きさに比例する
          const rest = button / 2 + NOTCH_GAP;
          const center = rest + shift;
          const radius = (button / 2) * scale + NOTCH_GAP;
          // 角に近づくほど、左辺と上辺へつなぐ円弧を大きくする（最後に NOTCH_FILLET）
          const fillet = NOTCH_FILLET * Math.min(Math.max(center / rest, 0), 1);
          path.setAttribute("d", notchPath(center, radius, fillet));
          notch.style.opacity = "1";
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
