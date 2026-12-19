import { animate } from "animejs";
import { type ReactNode, useLayoutEffect, useRef, useState } from "react";

import { NOTCH_GAP, setNotchExtend } from "@/layout/CornerNotch";
import { reducedMotion } from "@/motion/reducedMotion";

const IN_MS = 500;
const OUT_MS = 320;

/**
 * 左上のメニューの右に並べるボタン。増えるときは、メニューの下から右へ滑り出て大きくなり、凹みも同じ長さだけ伸びる。
 * 減るときは逆に戻り、戻りきってから外す。`show` が false の間も、外すまでは最後の `children` を見せる
 */
export function RowButton({ show, children }: { show: boolean; children: ReactNode }) {
  const [kept, setKept] = useState<ReactNode>(null);
  if (show && kept !== children) setKept(children);
  const present = kept !== null;
  const ref = useRef<HTMLDivElement>(null);
  // 出ている度合い（0 でメニューの下、1 で定位置）。途中で向きが変わったら、今の所から戻す
  const progress = useRef({ shown: 0 });

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const state = progress.current;
    const draw = () => {
      const step = el.offsetWidth + NOTCH_GAP;
      const shown = Math.max(state.shown, 0);
      el.style.transform =
        shown === 1 ? "" : `translateX(${(shown - 1) * step}px) scale(${0.4 + 0.6 * shown})`;
      el.style.opacity = String(Math.min(shown * 2, 1));
      setNotchExtend("top-left", shown * step);
    };
    const done = () => {
      draw();
      if (!show) setKept(null);
    };
    const to = show ? 1 : 0;
    if (reducedMotion()) {
      state.shown = to;
      done();
      return;
    }
    draw();
    const anim = animate(state, {
      shown: to,
      duration: show ? IN_MS : OUT_MS,
      ease: show ? "outBack(1.4)" : "inOutCubic",
      onUpdate: draw,
      onComplete: done,
    });
    return () => {
      anim.cancel();
    };
  }, [show, present]);

  if (!present) return null;
  return (
    <div
      ref={ref}
      className="pointer-events-auto absolute top-[calc(var(--notch-center)-var(--notch-button)/2)] left-[calc(var(--notch-center)+var(--notch-button)/2+8px)]"
    >
      {kept}
    </div>
  );
}
